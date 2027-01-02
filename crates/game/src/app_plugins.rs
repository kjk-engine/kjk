//! The game's plugins, as the groups that the rendering hub's run adds to
//! the app (`game_render::runtime::run`), in the order the run adds them:
//! `engine`, `extras`, `play`, `screens` and `tools`. A group adds the
//! hub's own plugins that sit among the game's at the places they take as
//! arguments, so the order of every plugin stays the game's to keep. A view
//! of the game that a new group needs is added here, not in the hub.

use bevy::app::Plugins;
use bevy::prelude::*;

use crate::model_spawn::RenderHub;

/// The engine's plugins after Bevy's own: the window's icon (with a
/// window), the pipelines' cache on disk, DLSS, FSR, frame generation, the
/// latency's pacing and the passes' timings, where the launch's lap of the engine ends (`laps`),
/// then ReShade, the hub's scene (`scene`), the schedules' executors and
/// the hub's extract gates (`gates`).
pub fn engine<S, G>(
    app: &mut App,
    (window, laps): (bool, &mut crate::launch_times::Laps),
    scene: impl Plugins<S>,
    gates: impl Plugins<G>,
) {
    if window {
        app.add_plugins(crate::window_icon::WindowIconPlugin);
    }
    // Loaded before FSR and the scene, so that Bevy's `PipelineCache` and
    // FSR's worker share it.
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
    app.add_plugins(crate::view_cache::ViewCachePlugin);
    app.add_plugins(crate::latency::LatencyPlugin);
    app.add_plugins(crate::pass_times::PassTimesPlugin);
    laps.lap("engine (window, render device)");
    // After Bevy's render plugin, which makes the render device that loads
    // ReShade's Vulkan layer.
    app.add_plugins(crate::reshade::ReshadePlugin { window });
    app.add_plugins((scene, crate::executors::ExecutorsPlugin, gates));
}

/// What a run adds beside the play, by what it runs (`extras`).
pub struct Extras<H> {
    /// The scene has thunder to play, or the run asks for sound.
    pub thunder: bool,
    /// The first-run setup.
    pub setup: Option<crate::setup::SetupPlugin>,
    /// A story of the UI catalogue.
    pub catalogue: Option<crate::catalogue_view::CataloguePlugin<H>>,
    /// The sim's placeholder world, stepped live.
    pub sim: Option<crate::sim_host::SimSetup>,
    /// The menu's game in a window, which friends join through Steam.
    pub steam_menu: bool,
}

/// The sound of a scene with thunder, the first-run setup, the UI
/// catalogue, the sim's view and the Steam join, each when the run has it.
pub fn extras<H: RenderHub>(app: &mut App, extras: Extras<H>) {
    if extras.thunder {
        // Its mixer first, so the plugin opens no menu one.
        crate::sound::install(app.world_mut(), crate::sound::Bank::default());
        app.add_plugins(crate::sound::SoundPlugin)
            .insert_resource(crate::sound::SceneClock);
    }
    if let Some(setup) = extras.setup {
        app.add_plugins(setup);
    }
    if let Some(catalogue) = extras.catalogue {
        app.add_plugins((crate::sound::SoundPlugin, catalogue));
    }
    if let Some(setup) = extras.sim {
        app.add_plugins((
            crate::sim_host::SimHostPlugin::new(setup),
            crate::sim_view::SimViewPlugin,
        ));
    }
    #[cfg(feature = "steam")]
    if extras.steam_menu {
        app.add_plugins(crate::steam_join::SteamJoinPlugin);
    }
    #[cfg(not(feature = "steam"))]
    let _ = extras.steam_menu;
}

/// How the play starts (`play`).
pub struct Play {
    /// The run's own session, loading behind the loading screen.
    pub launch: Option<crate::session_flow::Launch>,
    /// The main menu, which plays the splash screen first.
    pub menu: bool,
    /// A run without a window, which plays no movie or splash screen.
    pub headless: bool,
}

/// The hub's plugins that sit among the play's (`play`).
pub struct PlayHub<N, B, M, R> {
    /// After the play view: the hub's near cut.
    pub near_cut: N,
    /// After the blades' effects: the hub's overlay of the sim's blades.
    pub blade_debug: B,
    /// After the fades of the views: the hub's view of what is made.
    pub made_view: M,
    /// Among the views of play: the hub's remote view.
    pub remote_view: R,
}

/// The play, dormant until a session starts (`launch`, the run's own, or
/// one the menu starts): the sim's host, the play view and its effects, the
/// views, the HUD, the session's flow, the movies and the splash screen.
pub fn play<H: RenderHub, N, B, M, R>(
    app: &mut App,
    Play {
        launch,
        menu,
        headless,
    }: Play,
    hub: PlayHub<impl Plugins<N>, impl Plugins<B>, impl Plugins<M>, impl Plugins<R>>,
) {
    let flow = launch.map_or_else(
        crate::session_flow::SessionFlowPlugin::default,
        crate::session_flow::SessionFlowPlugin::launching,
    );
    app.add_plugins((
        crate::sim_host::SimHostPlugin::dormant(),
        (
            crate::play_view::PlayViewPlugin::<H>::default(),
            hub.near_cut,
        ),
        (
            crate::ambient_fx::AmbientFxPlugin,
            crate::ground_shake::GroundShakePlugin,
        ),
        crate::sound::SoundPlugin,
        (
            crate::blade_fx::BladeFxPlugin,
            hub.blade_debug,
            crate::landing_fx::LandingFxPlugin,
        ),
        crate::shot_fx::ShotFxPlugin,
        (crate::power_fx::PowerFxPlugin, crate::blasts::BlastsPlugin),
        crate::lifecycle_view::LifecycleViewPlugin::<H>::default(),
        (
            crate::fade_view::FadeViewPlugin::<H::Material>::default(),
            crate::going_view::GoingViewPlugin::<H::Material>::default(),
            crate::camera_tune::BodyFadePlugin::<H::Material>::default(),
            hub.made_view,
        ),
        crate::video_effect::VideoEffectPlugin,
        crate::hud::HudPlugin::<H::Material>::default(),
        flow,
        (
            crate::ambience::AmbiencePlugin,
            crate::minigame_view::MinigameViewPlugin::<H>::default(),
            crate::script_fx::ScriptFxPlugin::<H>::default(),
            crate::blaster_view::BlasterViewPlugin::<H>::default(),
            crate::grenade_view::GrenadeViewPlugin::<H>::default(),
            hub.remote_view,
            // KOTOR's own opening logo movies (`leclogo`, `biologo`,
            // `legal`) are skipped at startup; `SplashPlugin` plays kjk's
            // own Möbius splash screen instead.
            crate::movie_view::MovieViewPlugin::<H::Material>::new(
                false,
                crate::movie_view::played(headless),
            ),
            crate::splash::SplashPlugin {
                enabled: menu
                    && !headless
                    && !crate::session_flow::skips_logos()
                    && !crate::splash::skipped(),
            },
        ),
    ))
    .init_resource::<crate::bolt_hits::BoltHits>();
}

/// What the game's screens open with (`screens`).
pub struct Screens<'a> {
    /// The screen to open: the main menu, or none over a game.
    pub start: Option<&'static str>,
    /// The combat modes the run names.
    pub combat_modes: &'a sim::CombatModeRegistry,
    /// The menu or the loading screen, which fill the window's height.
    pub black: bool,
    /// The menu in a window with no commands, which loads its screens while
    /// the window opens.
    pub non_blocking: bool,
}

/// The game's screens and the views behind them: the settings, the
/// display, the menus of play, the mods' views and combat modes, and the
/// screens themselves (`ui_view`). The hub's offers of the menu
/// (`menu_offers`) follow the display.
pub fn screens<H: RenderHub, O>(app: &mut App, screens: Screens, menu_offers: impl Plugins<O>) {
    if !screens.combat_modes.is_empty()
        && !app
            .world()
            .contains_resource::<crate::settings::ActiveModInputs>()
    {
        let initial_tsl = app
            .world()
            .get_resource::<crate::session_flow::RunContext>()
            .and_then(|ctx| ctx.profile.as_ref().map(|(_, loaded)| loaded.profile.game))
            .or_else(crate::screens::first_campaign)
            == Some(vfs::Game::Kotor2);
        let mut mod_inputs = session::mod_hooks::ModInputs::default();
        mod_inputs.merge_combat_modes(screens.combat_modes, initial_tsl);
        app.insert_resource(crate::settings::ActiveModInputs(mod_inputs));
    }
    app.add_plugins((
        crate::settings::SettingsPlugin,
        (crate::display::DisplayPlugin, menu_offers),
        crate::loot::LootPlugin,
        (
            crate::lock_view::LockViewPlugin,
            crate::ui_sounds::UiSoundsPlugin,
        ),
        crate::use_view::UseViewPlugin,
        (
            crate::target_view::TargetViewPlugin,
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
            (
                crate::crafts_around::CraftsAroundPlugin,
                crate::vehicle_use::VehicleUsePlugin,
            ),
            crate::space_view::SpaceViewPlugin,
            crate::port_sky::PortSkyPlugin,
            crate::landing_view::LandingViewPlugin,
            (
                crate::ship_inside::ShipInsidePlugin,
                crate::behind::BehindPlugin,
                crate::hull_shake::HullShakePlugin,
            ),
            crate::exterior_sun::ExteriorSunPlugin,
            crate::weapon_set_view::WeaponSetViewPlugin,
            crate::form_view::FormViewPlugin,
        ),
        crate::merchant::MerchantPlugin,
        crate::pazaak_view::PazaakViewPlugin,
        crate::terminal::TerminalPlugin,
        crate::character::CharacterPlugin,
        (
            crate::script_screens::ScriptScreensPlugin,
            crate::mod_screens::ModScreensPlugin,
        ),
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
    if screens.black {
        app.insert_resource(ClearColor(Color::BLACK));
    }
    let start = screens.start;
    if screens.non_blocking {
        let pending = crate::launch_times::timed(
            "app/game plugins/game screens",
            crate::screens::take_or_start_screens,
        );
        let plugin = match pending {
            Ok(ready) => crate::ui_view::UiViewPlugin::<H>::new(
                ready
                    .inspect_err(|error| warn!("the game's screens: {error}"))
                    .ok(),
                start,
            ),
            Err(handle) => crate::ui_view::UiViewPlugin::<H>::pending(handle, start),
        };
        app.add_plugins(plugin);
    } else {
        let assets = crate::launch_times::timed(
            "app/game plugins/game screens",
            crate::screens::screen_assets,
        )
        .inspect_err(|error| warn!("the game's screens: {error}"))
        .ok();
        app.add_plugins(crate::ui_view::UiViewPlugin::<H>::new(assets, start));
    }
}

/// The console with the run's commands (`commands`), the launch's
/// timings, the memory each load takes, the lost device's report, the render
/// facts, the video memory budget, the perf server, the frames in flight and the pictures. A
/// headless run with commands exits when they are done.
pub fn tools(app: &mut App, commands: Vec<console::Command>, headless: bool) {
    app.insert_resource(crate::console_view::Scripted(!commands.is_empty()));
    let exit_when_done = headless && !commands.is_empty();
    app.add_plugins((
        console::ConsolePlugin {
            commands,
            exit_when_done,
        },
        crate::launch_times::LaunchTimesPlugin,
        crate::load_memory::LoadMemoryPlugin,
        crate::crash::DeviceLostPlugin,
        crate::render_facts::RenderFactsPlugin,
        crate::video_memory::VideoMemoryPlugin,
        crate::perf_server::PerfServerPlugin,
        crate::frames_in_flight::FramesInFlightPlugin { headless },
        crate::picture::PicturePlugin,
    ));
}
