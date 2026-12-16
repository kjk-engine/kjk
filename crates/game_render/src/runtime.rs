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
use console::{CaptureTarget, Command, ConsolePlugin, DumpFacts, RunFolder};
use kjk_game::display::game_window;
use kjk_game::render_options::parse_vulkan_extra_exts;
use kjk_game::run_files::create_run_folder;
use kjk_game::scene::{FrameSize, Headless, SceneContent};
use kjk_game::screens::{add_games, back_saves_up, screen_assets, take_or_start_screens};
use kjk_game::viewer::LoadedScene;

/// Installs the program's rendering systems in crates of their own
/// (`systems::SystemCrate`), with the game's own area builders (the rain's
/// map, its runoff, the fitted lights and the fog's beam maps). A program
/// calls it once, before it loads its first area. A test or a tool that
/// has no systems passes none.
///
/// Panics, naming the system, when the systems clash with the game or with
/// each other, or when a second call gives other systems
/// (`systems::install`).
pub fn install(systems: &'static [kjk_game::systems::SystemCrate]) {
    let shaders: Vec<&str> = kjk_game::shader_checks::SHADERS
        .iter()
        .map(|(file, _)| *file)
        .collect();
    kjk_game::systems::install(
        systems,
        &kjk_game::systems::GameNames {
            builders: &[
                crate::rain::AREA_BUILDER,
                crate::rain_runoff::AREA_BUILDER,
                crate::fitted_lights::AREA_BUILDER,
                crate::fog_beams::AREA_BUILDER,
            ],
            attributes: &crate::warmup::ATTRIBUTES,
            shaders: &shaders,
            hub_shaders: &crate::shaders::SHADERS,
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
    pub profile: Option<(PathBuf, std::sync::Arc<kjk_game::profile::LoadedProfile>)>,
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
        .insert_resource(kjk_game::session_flow::RunContext {
            profile: options.profile,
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
        render_creation: match kjk_game::render_options::asked() {
            Some(false) => bevy::render::settings::WgpuSettings {
                disabled_features: Some(kjk_game::render_options::RAY_FEATURES),
                ..default()
            }
            .into(),
            _ => default(),
        },
        ..default()
    };
    let mut laps = kjk_game::launch_times::Laps::new("app");
    // NVIDIA's runtime wants the project's id before the render device is
    // made (Bevy's DLSS panics without it).
    #[cfg(all(feature = "dlss", any(windows, target_os = "linux")))]
    app.insert_resource(kjk_game::temporal::dlss_project_id());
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
        .add_plugins(kjk_game::window_icon::WindowIconPlugin)
        .insert_resource(CaptureTarget::PrimaryWindow);
    }
    // Load the persistent wgpu pipeline cache before FSR and scene plugins so
    // both Bevy's `PipelineCache` and FSR's worker share it.
    app.add_plugins(kjk_game::pipeline_disk_cache::PipelineDiskCachePlugin);
    #[cfg(all(feature = "dlss", any(windows, target_os = "linux")))]
    app.add_plugins((
        bevy::anti_alias::fxaa::FxaaPlugin,
        bevy::anti_alias::smaa::SmaaPlugin,
        bevy::anti_alias::taa::TemporalAntiAliasPlugin,
        bevy::anti_alias::contrast_adaptive_sharpening::CasPlugin,
        kjk_game::dlss_pass::KjkDlssPlugin,
    ));
    #[cfg(feature = "fsr")]
    app.add_plugins(kjk_game::fsr_pass::FsrPlugin);
    app.add_plugins(kjk_game::frame_gen::FrameGenPlugin);
    app.add_plugins(kjk_game::pass_times::PassTimesPlugin);
    laps.lap("engine (window, render device)");
    // After Bevy's render plugin, which makes the render device that loads
    // ReShade's Vulkan layer.
    app.add_plugins(kjk_game::reshade::ReshadePlugin {
        window: !options.headless,
    });
    app.add_plugins((
        ScenePlugin,
        kjk_game::executors::ExecutorsPlugin,
        crate::extract_gates::ExtractGatesPlugin,
    ));
    if thunder {
        // Its mixer first, so the plugin opens no menu one.
        kjk_game::sound::install(app.world_mut(), kjk_game::sound::Bank::default());
        app.add_plugins(kjk_game::sound::SoundPlugin)
            .insert_resource(kjk_game::sound::SceneClock);
    }
    if let Some(setup) = setup {
        app.add_plugins(setup);
    }
    if let Some(catalogue) = catalogue {
        app.add_plugins((kjk_game::sound::SoundPlugin, catalogue));
    }
    if let Some(setup) = sim {
        app.add_plugins((
            kjk_game::sim_host::SimHostPlugin::new(*setup),
            kjk_game::sim_view::SimViewPlugin,
        ));
    }
    // The menu and the loading screen fill the window's height; the sides
    // stay black.
    let black = menu || launch.is_some();
    // The menu's game in a window is the one friends join and are joined
    // from; a headless or scripted run never shows the player in Steam.
    #[cfg(feature = "steam")]
    if menu && !options.headless && options.script.is_empty() {
        app.add_plugins(kjk_game::steam_join::SteamJoinPlugin);
    }
    if black {
        // The play waits, dormant, for a session the menu starts (or the
        // run's own, loading meanwhile).
        let flow = launch.map_or_else(
            kjk_game::session_flow::SessionFlowPlugin::default,
            kjk_game::session_flow::SessionFlowPlugin::launching,
        );
        app.add_plugins((
            kjk_game::sim_host::SimHostPlugin::dormant(),
            (
                kjk_game::play_view::PlayViewPlugin::<crate::render_hub::Hub>::default(),
                crate::near_cut::NearCutPlugin,
            ),
            (
                crate::combat_fx::CombatFxPlugin,
                kjk_game::ambient_fx::AmbientFxPlugin,
            ),
            kjk_game::sound::SoundPlugin,
            (
                kjk_game::blade_fx::BladeFxPlugin,
                kjk_game::landing_fx::LandingFxPlugin,
            ),
            crate::body_marks::BodyMarksPlugin,
            kjk_game::shot_fx::ShotFxPlugin,
            (
                kjk_game::power_fx::PowerFxPlugin,
                kjk_game::blasts::BlastsPlugin,
            ),
            crate::force_view::ForceViewPlugin,
            kjk_game::lifecycle_view::LifecycleViewPlugin::<crate::render_hub::Hub>::default(),
            (
                kjk_game::fade_view::FadeViewPlugin::<crate::material::OdysseyMaterial>::default(),
                kjk_game::going_view::GoingViewPlugin::<crate::material::OdysseyMaterial>::default(
                ),
                kjk_game::camera_tune::BodyFadePlugin::<crate::material::OdysseyMaterial>::default(
                ),
                crate::holo_view::HoloViewPlugin,
                crate::stealth_view::StealthViewPlugin,
                crate::severing::SeveringPlugin,
                crate::script_glow_view::ScriptGlowViewPlugin,
                crate::made_view::MadeViewPlugin,
            ),
            kjk_game::video_effect::VideoEffectPlugin,
            kjk_game::hud::HudPlugin::<crate::material::OdysseyMaterial>::default(),
            flow,
            (
                kjk_game::ambience::AmbiencePlugin,
                kjk_game::minigame_view::MinigameViewPlugin::<crate::render_hub::Hub>::default(),
                kjk_game::script_fx::ScriptFxPlugin::<crate::render_hub::Hub>::default(),
                kjk_game::blaster_view::BlasterViewPlugin::<crate::render_hub::Hub>::default(),
                kjk_game::grenade_view::GrenadeViewPlugin::<crate::render_hub::Hub>::default(),
                crate::remote_view::RemoteViewPlugin,
                // KOTOR's own opening logo movies (`leclogo`, `biologo`,
                // `legal`) are skipped at startup; `SplashPlugin` plays kjk's
                // own Möbius splash screen instead.
                kjk_game::movie_view::MovieViewPlugin::<crate::material::OdysseyMaterial>::new(
                    false,
                    kjk_game::movie_view::played(options.headless),
                ),
                kjk_game::splash::SplashPlugin {
                    enabled: menu
                        && !options.headless
                        && !kjk_game::session_flow::skips_logos()
                        && !kjk_game::splash::skipped(),
                },
            ),
        ))
        .init_resource::<kjk_game::bolt_hits::BoltHits>();
    }
    if let Some(start) = screens {
        if !combat_modes.is_empty()
            && !app
                .world()
                .contains_resource::<kjk_game::settings::ActiveModInputs>()
        {
            let initial_tsl = app
                .world()
                .get_resource::<kjk_game::session_flow::RunContext>()
                .and_then(|ctx| ctx.profile.as_ref().map(|(_, loaded)| loaded.profile.game))
                .or_else(kjk_game::menu_figure::newest_campaign)
                == Some(vfs::Game::Kotor2);
            let mut mod_inputs = session::mod_hooks::ModInputs::default();
            mod_inputs.merge_combat_modes(&combat_modes, initial_tsl);
            app.insert_resource(kjk_game::settings::ActiveModInputs(mod_inputs));
        }
        app.add_plugins((
            kjk_game::settings::SettingsPlugin,
            (
                kjk_game::display::DisplayPlugin,
                crate::menu_offers::MenuOffersPlugin,
            ),
            kjk_game::loot::LootPlugin,
            (
                kjk_game::lock_view::LockViewPlugin,
                kjk_game::ui_sounds::UiSoundsPlugin,
            ),
            kjk_game::use_view::UseViewPlugin,
            (
                kjk_game::target_view::TargetViewPlugin,
                crate::target_glow::TargetGlowPlugin,
                kjk_game::stim_fx::StimFxPlugin,
            ),
            (
                kjk_game::bark_view::BarkViewPlugin,
                kjk_game::arena::ArenaPlugin,
                kjk_game::console_view::ConsoleViewPlugin,
                kjk_game::floaty_view::FloatyViewPlugin,
                kjk_game::message_log::MessageLogPlugin,
            ),
            kjk_game::party_calls::PartyCallsPlugin,
            (
                kjk_game::leader_view::LeaderViewPlugin,
                kjk_game::holster_view::HolsterViewPlugin,
                kjk_game::weapon_set_view::WeaponSetViewPlugin,
                kjk_game::form_view::FormViewPlugin,
            ),
            kjk_game::merchant::MerchantPlugin,
            kjk_game::pazaak_view::PazaakViewPlugin,
            kjk_game::terminal::TerminalPlugin,
            kjk_game::character::CharacterPlugin,
            kjk_game::script_screens::ScriptScreensPlugin,
            (
                kjk_game::save_view::SaveViewPlugin,
                kjk_game::save_shot::SaveShotPlugin,
                kjk_game::report::ReportPlugin,
                kjk_game::photo_mode::PhotoModePlugin,
            ),
        ));
        app.add_plugins((
            kjk_game::view_mods::ViewModPlugin,
            kjk_game::combat_modes::CombatModesPlugin,
        ));
        if black {
            app.insert_resource(ClearColor(Color::BLACK));
        }
        let non_blocking_screens = menu && !options.headless && options.commands.is_empty();
        if non_blocking_screens {
            let pending = kjk_game::launch_times::timed(
                "app/game plugins/game screens",
                take_or_start_screens,
            );
            let plugin = match pending {
                Ok(ready) => kjk_game::ui_view::UiViewPlugin::<crate::render_hub::Hub>::new(
                    ready
                        .inspect_err(|error| warn!("the game's screens: {error}"))
                        .ok(),
                    start,
                ),
                Err(handle) => kjk_game::ui_view::UiViewPlugin::<crate::render_hub::Hub>::pending(
                    handle, start,
                ),
            };
            app.add_plugins(plugin);
        } else {
            let assets =
                kjk_game::launch_times::timed("app/game plugins/game screens", screen_assets)
                    .inspect_err(|error| warn!("the game's screens: {error}"))
                    .ok();
            app.add_plugins(
                kjk_game::ui_view::UiViewPlugin::<crate::render_hub::Hub>::new(assets, start),
            );
        }
    }
    app.insert_resource(kjk_game::console_view::Scripted(
        !options.commands.is_empty(),
    ));
    let exit_when_done = options.headless && !options.commands.is_empty();
    app.add_plugins((
        ConsolePlugin {
            commands: options.commands,
            exit_when_done,
        },
        kjk_game::launch_times::LaunchTimesPlugin,
        kjk_game::crash::DeviceLostPlugin,
        kjk_game::render_facts::RenderFactsPlugin,
        kjk_game::perf_server::PerfServerPlugin,
        kjk_game::frames_in_flight::FramesInFlightPlugin {
            headless: options.headless,
        },
        kjk_game::picture::PicturePlugin,
    ))
    .add_systems(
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
        kjk_game::perf::start();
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
