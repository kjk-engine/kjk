//! `kjk_game`, the runtime `kjk` plays in: the play view, the screens, sound
//! and movies, the sim's host, and the sessions it hosts or joins. The
//! rendering hub (`game_render`) sits above this crate. It holds the
//! rendering, and it builds the Bevy app and runs it. The command line, the verbs that check and
//! measure and the playthroughs are the binary's (`launcher`, library `kjk`),
//! built on this one so that a change to them rebuilds only them.

#[macro_use]
extern crate outln;

pub(crate) use sim::pending;

/// The build's release tag and git commit, supplied once at startup by the
/// binary (`launcher`) so `game`'s build script does not watch git state or
/// sibling crates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuildStamp {
    pub version: &'static str,
    pub git_sha: &'static str,
}

static BUILD_STAMP: std::sync::OnceLock<BuildStamp> = std::sync::OnceLock::new();

/// Sets the process's build stamp. Called once at startup by the launcher.
pub fn set_build_stamp(stamp: BuildStamp) {
    let _ = BUILD_STAMP.set(stamp);
}

/// The process's build stamp, or a placeholder (`dev` / `unknown`) when a
/// test or tool runs `kjk_game` without the launcher.
pub fn build_stamp() -> BuildStamp {
    BUILD_STAMP.get().copied().unwrap_or(BuildStamp {
        version: "dev",
        git_sha: "unknown",
    })
}

pub mod acting;
pub mod active_scenes;
mod aim_assist_tune;
mod aim_pose;
#[cfg(feature = "probes")]
pub mod aim_pose_probes;
pub mod alignment_look;
pub mod ambience;
pub mod ambient_fx;
pub mod ambient_occlusion;
pub mod anim_audit_log;
pub mod app_plugins;
pub mod area_builds;
pub mod area_data;
pub mod area_wind;
pub mod arena;
mod armory;
pub mod asset_shelf;
pub mod bake_fingerprint;
pub mod bark_view;
pub mod battle_music;
pub mod behind;
pub mod blade_fx;
pub mod blaster_view;
mod blasts;
pub mod bolt_hits;
pub mod by_hand;
pub mod camera_trace;
pub mod camera_tune;
pub mod campaign_cells;
pub mod campaign_host;
mod campaign_view;
pub mod cast;
pub mod cell_frames;
pub mod cell_loader;
pub mod character;
mod charts;
pub mod clip_events;
pub mod cloth_wind;
pub mod cloud_shade;
pub mod combat_modes;
pub mod console_view;
pub mod course;
pub mod crafts_around;
pub mod crash;
pub mod creature_file;
pub mod creature_prints;
pub mod crowns;
pub mod dangly;
pub mod debug_terminal;
pub mod detail_normals;
pub mod dialogue_view;
pub mod dismemberment;
pub mod display;
#[cfg(dlss)]
mod dlss_pass;
pub mod doorway_cut;
#[cfg(feature = "probes")]
pub mod doorway_probes;
pub mod doorway_walls;
pub mod doorways;
mod dotenv;
pub mod draw_anim;
pub mod drawn_floor;
pub mod drawn_map;
pub mod emitter_view;
mod executors;
pub mod exposure;
pub mod exterior_sun;
pub mod face;
mod fade_view;
pub mod fight_effects;
pub mod fight_rooms;
pub mod first_person;
pub mod fixed_bounds;
pub mod flight_autosave;
pub mod flight_writer;
pub mod floaty_view;
mod floor_arena;
pub mod flora;
pub mod flora_rules;
pub mod foot_plant;
#[cfg(feature = "probes")]
pub mod foot_plant_probes;
pub mod footprints;
pub mod force_fx;
mod form_view;
mod fp_block;
pub mod fp_hands;
#[cfg(feature = "probes")]
pub mod fp_pose_probes;
pub mod fp_tune;
pub mod frame_gen;
mod frames_in_flight;
mod fsr_pass;
#[cfg(feature = "probes")]
pub use fsr_pass::release_probes as fsr_release_probes;
pub mod dunes;
pub mod falls;
pub mod fx_model;
mod gait;
#[cfg(feature = "probes")]
pub mod gait_probes;
pub mod going_view;
mod gpu_load;
pub mod gpu_particles;
pub mod port_sky;
pub mod server_ports;
pub mod ship_inside;
pub mod ship_rooms;
pub mod ship_sounds;
pub mod space_arena;
pub mod space_bodies;
pub mod space_sky;
pub mod space_trips;
mod space_view;
pub mod stage_cells;
pub use gpu_load::{GpuLoad, gpu_pressure_bps, set_test_gpu_pressure_bps_override};
pub mod floor_bake;
pub mod floor_pieces;
pub mod floor_shape;
pub mod graphics_guard;
pub mod grapple_view;
pub mod grass_blades;
pub mod grass_load;
mod grenade_view;
pub mod ground;
mod ground_lean;
pub mod ground_query;
pub mod ground_shake;
pub mod ground_stamps;
pub mod ground_stones;
pub mod grunts;
pub mod gui_scene;
pub mod hanging;
pub mod hanging_bake;
pub mod hardware_budget;
pub mod hatches;
mod head_look;
#[cfg(feature = "probes")]
pub mod head_look_probes;
pub mod headgear;
pub mod heat_haze;
pub mod hilt_stow;
pub mod holdings;
pub mod holster_view;
pub mod host_cells;
mod hud;
pub mod hud_api;
pub mod hull_shake;
pub mod import_verbs;
pub mod impostor;
pub mod impostor_bake;
pub mod impostor_band;
pub mod input_devices;
pub mod installs;
mod ja_footsteps;
pub mod joystick;
pub mod lamps;
mod landing_fx;
mod landing_view;
#[cfg(feature = "probes")]
pub use landing_view::probes as landing_view_probes;
#[cfg(feature = "probes")]
pub use space_view::probes as space_view_probes;
pub mod latency;
pub mod launch_times;
pub mod leader_view;
pub mod leaf_sheets;
pub mod left_scenes;
pub mod level_data;
pub mod lifecycle;
pub mod lifecycle_view;
pub mod limb_sway;
mod mod_costs;
pub mod surface_bark;
pub mod surface_built;
pub mod surface_ground;
pub mod surface_walls;
pub mod wall_bake;
pub mod wall_shape;
#[cfg(feature = "probes")]
pub use lifecycle_view::scene_hold_probes;
pub mod light_mode;
pub mod light_probes;
pub mod lighting_bakes;
pub mod lights;
pub mod limbs;
pub mod line_map;
pub mod load_memory;
mod loaded_look;
pub mod lobby_guest;
pub mod lobby_host;
mod lock_view;
pub mod look_file;
pub mod loose_parts;
pub mod loose_view;
mod loot;
pub mod lost_work;
pub mod model_file;
pub mod speech;
#[cfg(feature = "probes")]
pub use loot::{dumped as dumped_loot, pointer_probes as loot_pointer_probes};
pub mod made;
mod map_view;
pub mod material_maps;
mod menu_figure;
pub mod model_glb;
#[cfg(feature = "probes")]
pub use menu_figure::probes as menu_figure_probes;
#[cfg(feature = "probes")]
pub mod m4_stream_probes;
mod merchant;
mod message_log;
#[cfg(feature = "checks")]
pub mod minigame_bot;
mod minigame_view;
#[cfg(feature = "probes")]
pub mod mod_anim_probes;
pub mod mod_anims;
pub mod mod_hooks;
#[cfg(all(feature = "probes", feature = "wasm-mods"))]
pub mod mod_screen_probes;
mod mod_screens;
pub mod mod_sync;
pub mod model_fx;
pub mod model_spawn;
pub mod modules;
pub mod movie_verbs;
mod movie_view;
pub mod moving_parts;
pub mod net_cells;
pub mod net_feel;
mod net_graph;
pub mod net_join;
mod net_thread;
pub mod night_eye;
pub mod odyssey_anim;
pub mod own_character;
pub mod own_host;
#[cfg(feature = "probes")]
pub mod own_host_probes;
pub mod pad;
mod party_calls;
pub mod passes;
pub mod pazaak_view;
pub mod perf;
pub mod persona;
pub mod photo_mode;
mod picture;
pub mod pipeline_disk_cache;
pub mod pipelines;
pub mod placeable_light;
pub mod play;
pub mod play_view;
mod power_fx;
pub mod preload;
pub mod prepasses;
pub mod presented_universe;
#[cfg(feature = "probes")]
pub mod probe_kit;
pub mod profile;
pub mod profile_mode;
pub mod progress;
pub mod project_props;
pub mod quad_batch;
pub mod ragdolls;
pub mod recoil;
pub mod redo;
pub mod replacement;
pub mod report;
pub mod report_perf;
mod rulebook_text;
pub mod screens;
pub mod scripted_input;
pub mod scripted_walk;
pub mod splash;
pub mod stream_loader;
pub mod stream_policy;
#[cfg(feature = "probes")]
pub mod stream_probes;
pub mod sun;
pub mod surface;
pub mod surroundings;
#[cfg(feature = "probes")]
pub mod system_probes;
pub mod systems;
pub mod teardown;
pub mod tone;
pub mod unlit_lightmap;
pub mod view_mods;
pub mod vram_pool;
pub mod water_field;
pub mod water_files;
pub mod water_sdf;
pub mod water_spectrum;
pub use minigame_view::takes_view;
#[cfg(feature = "probes")]
pub use prepasses::load_check_probes;
pub use ragdolls::{
    Doll, SwingPass, blade_hit_part, blade_joint_clears, blade_part_frame, blade_primary_part,
    blade_severable_parts, build_blade_slice_plane, doll_fits, part_subtree_mask,
    resolve_blade_local_plane,
};
#[cfg(feature = "probes")]
pub use ui_view::{hide_probes, in_game_screens_probes, world_rest_probes};
pub use universe_host::stepper as universe_worker;
pub mod catalogue_view;
pub mod story_watch;

#[cfg(feature = "probes")]
pub mod held_probes;
#[cfg(feature = "probes")]
pub use loose_parts::probes as loose_turn_probes;
pub mod live_env;
pub mod neutral_stage;
pub mod particle_light;
mod particle_surfaces;
pub mod pass_times;
mod perf_server;
pub mod render_facts;
pub mod render_options;
pub mod reshade;
mod rig_ground;
pub mod rig_timeline;
#[cfg(feature = "probes")]
pub mod rise_probes;
pub mod rolloff;
pub mod room_queries;
#[cfg(feature = "probes")]
pub use room_queries::probes as room_query_probes;
pub mod run_files;
mod saber_flight;
pub mod sand_gust;
pub mod sand_relief;
pub mod sand_rise;
pub mod save_shot;
mod save_thread;
pub mod save_view;
pub mod scene;
pub mod scene_camera;
pub mod scene_view;
pub mod script_fx;
mod script_screens;
pub mod seat_tokens;
pub mod session_flow;
pub mod settings;
pub mod setup;
pub use crate::pipelines::LATE_PIPELINE;
pub use settings::{key_bindings, key_rows};
pub mod distance_file;
pub mod shader_checks;
pub mod shader_data;
pub mod shading_file;
pub mod shadows;
pub mod shared_model;
pub mod sharpen;
pub mod shot_fx;
pub mod shots;
mod sim_blades;
pub mod sim_host;
mod sim_view;
pub mod sim_worker;
pub mod skeleton;
pub mod sky_file;
pub mod sky_now;
pub mod solo;
pub mod split_light;
pub mod stim_fx;
#[cfg(feature = "probes")]
pub use solo::reload_probes as solo_reload_probes;
pub mod sound;
pub mod speed_blur;
pub mod stage;
mod stance;
pub mod stance_sets;
#[cfg(feature = "steam")]
mod steam_join;
pub mod store_verbs;
pub mod stored_fill;
pub mod story_stage;
mod swallow;
pub mod target_view;
pub mod temporal;
pub mod terminal;
pub mod transcript;
pub mod transforms;
#[cfg(feature = "probes")]
pub mod transition_probes;
pub mod ui_composite;
mod ui_input;
pub mod ui_material;
pub mod ui_sounds;
pub mod ui_view;
pub mod upscale;
mod use_view;
pub mod vehicle_says;
pub mod vehicle_screen;
mod vehicle_shots;
pub mod vehicle_use;
pub mod video_effect;
pub mod video_memory;
pub mod view_cache;
pub mod view_clock;
pub mod view_material;
pub mod view_rng;
pub mod viewer;
pub mod viewer_ja;
pub mod viewer_rig;
pub mod visual_settings;
pub mod walk;
mod wardrobe;
mod weapon_set_view;
pub mod weapon_sounds;
pub mod weapons;
pub mod weather_data;
pub mod wind;
mod window_icon;
pub mod workbench_view;
pub mod worker;

use std::path::Path;

use vfs::Game;
use vfs::profile::JediAcademy;

/// The memory is kept only where both kinds of things have the same size and
/// alignment. Otherwise the new list starts with no memory.
pub(crate) fn emptied<T, U>(mut list: Vec<T>) -> Vec<U> {
    list.clear();
    list.into_iter().filter_map(|_| None).collect()
}

/// The network conditions for this side: `--netem`, else `KJK_NETEM`, else
/// a perfect network.
pub fn netem_conditions(netem: Option<&str>) -> Result<net::netem::Conditions, String> {
    let conditions = match netem {
        Some(text) => net::netem::Conditions::parse(text).map(Some),
        None => net::netem::Conditions::from_env(),
    };
    conditions
        .map(|conditions| conditions.unwrap_or(net::netem::Conditions::default()))
        .map_err(|error| error.to_string())
}

/// The play options of a networked run on `stage`, its players as `sheet`
/// on the party's bodies (`play::ROSTER`, the same on every machine).
fn net_play_options<'a>(
    stage: &'a str,
    arrive: Option<&'a str>,
    moves: Option<&'a str>,
    seats: u8,
    sheet: sim::combat::Sheet,
) -> play::Options<'a> {
    play::Options {
        aim: None,
        stage,
        arrive,
        bodies: Vec::new(),
        moves,
        camera: None,
        quirks: false,
        trace: None,
        hostile: &[],
        allies: &[],
        seats,
        sheet,
        guests: sim::Guests::Avatars,
        sim_blades: false,
        globals: &[],
        quests: &[],
        scripts: &[],
        followers: &[],
        gold: None,
        xp: None,
        items: &[],
        equip: &[],
        talk: None,
        at: None,
        party: &[],
        save: None,
        inexact: None,
        story: None,
        replay: None,
        seat: 0,
        made: None,
        profile: None,
        bake: None,
        combat_modes: sim::CombatModeRegistry::new(),
        force_stand_in: false,
    }
}

/// A hosted party set by hand (until saves carry one): who follows the
/// host, the party's gold, items and XP at the start, and script globals.
#[derive(Clone, Copy, Default)]
pub struct ByHandParty<'a> {
    pub followers: &'a [String],
    pub gold: Option<i32>,
    pub items: &'a [(String, u16)],
    pub xp: Option<i32>,
    /// Script globals set before the first step (`--global`).
    pub globals: &'a [(String, i32)],
}

/// What a hosted session is: its stage, its seats, where it listens, how
/// the network is shaped, its players' sheet, and its party by hand.
pub struct HostSpec<'a> {
    pub stage: &'a str,
    pub arrive: Option<&'a str>,
    pub seats: u8,
    /// What those who join play (`sim::Guests`).
    pub guests: sim::Guests,
    pub address: std::net::SocketAddr,
    pub sheet: sim::combat::Sheet,
    pub conditions: net::netem::Conditions,
    pub moves: Option<&'a str>,
    /// The host's scripted view turned to creatures with this tag.
    pub aim: Option<&'a str>,
    pub sim_blades: bool,
    /// A saved game to go on from (its module is the stage; the seats stay
    /// these, its guests taking its companions).
    pub save: Option<&'a sim::Save>,
    /// The id of `save` in the folder of the saves, when it is there.
    pub save_id: Option<&'a str>,
    /// The settings of the player count in the world. A run without a window has none.
    pub has_settings: bool,
    pub party: ByHandParty<'a>,
    /// Only players who prove this password join.
    pub password: Option<&'a str>,
    /// The character the host plays as, when one was made.
    pub made: Option<&'a ui::intent::CharacterDesc>,
    /// Steam friends join too (through Steam's relays, no port opened),
    /// where Steam is running.
    pub steam: bool,
    /// Open a join-code room (STUN UDP hole-punching, no port forwarding).
    pub relay: bool,
    /// Optional signaling Worker URL override (otherwise `KJK_RELAY_URL` / default).
    pub relay_url: Option<&'a str>,
    /// Where what takes a while is told (the loading screen's line).
    pub status: &'a (dyn Fn(String) + Sync),
    /// The co-op lobby already listening, whose players are kept: no port
    /// is bound then. `None` for the command line's hosts, which open no
    /// lobby.
    pub lobby: Option<solo::OpenNet>,
    /// Optional validated mod staging profile and runtime rulebook overlay.
    pub profile: Option<std::sync::Arc<profile::LoadedProfile>>,
    /// Optional `--bake <folder>` override for baked lightmaps.
    pub bake: Option<std::path::PathBuf>,
    /// Built-in native combat modes compiled into this build.
    pub combat_modes: sim::CombatModeRegistry,
    /// Overrides whether the host allows client-only mods (`None` defaults to
    /// `false` on duel and other player-against-player stages and `true` in
    /// co-op).
    pub allow_client_mods: Option<bool>,
    /// Force this hosted session onto stand-in JA assets and locked Classic
    /// KOTOR even when Jedi Academy is installed locally (e.g. a Classic-only
    /// co-op lobby so JA-less friends can join).
    pub force_stand_in: bool,
}

/// Default client-only mod policy for `level`: `false` on duel and other
/// player-against-player stages (`FriendlyFire::Full`), and `true` on co-op
/// stages (`FriendlyFire::Off` and `FriendlyFire::Area`).
pub fn default_allow_client_mods(level: &sim::Level) -> bool {
    level.friendly_fire() != sim::combat::FriendlyFire::Full
}

/// A socket bound to `address` that IPv4 players can reach too, with Steam
/// beside it when `steam` asks and Steam is running, and a join-code relay
/// beside it when configured (menu hosting).
pub fn listen_socket(
    address: std::net::SocketAddr,
    steam: bool,
) -> Result<net::io::Socket, String> {
    let socket = listen_socket_for(address, steam, 3)?;
    beside_relay(socket, false, None, 3)
}

/// Like `listen_socket`, sizing socket buffers for `seats`.
pub fn listen_socket_for(
    address: std::net::SocketAddr,
    steam: bool,
    seats: u8,
) -> Result<net::io::Socket, String> {
    let udp = net::io::Udp::bind_with(address, solo::clock(), net::io::SocketConfig::host(seats))
        .map_err(|error| format!("listen on {address}: {error}"))?;
    // A host no IPv4 player can reach would wait for players who all time
    // out (issue 340).
    if let Some(why) = udp.ipv4_refused() {
        return Err(format!(
            "Port {} is in use by another program for IPv4, so players could not join by an IPv4 address. Close the other program or host on another port. ({why})",
            address.port()
        ));
    }
    let socket = net::io::Socket::udp(udp);
    Ok(if steam { beside_steam(socket) } else { socket })
}

/// A hosted session ready to run: listening, its stage loaded, its
/// credentials made.
pub fn host_session(
    discovery: &vfs::Discovery,
    spec: HostSpec<'_>,
) -> Result<play::Loaded, String> {
    if !(1..=sim::MAX_SEATS).contains(&spec.seats) {
        return Err(format!("seats: 1 to {}", sim::MAX_SEATS));
    }
    let ByHandParty {
        followers,
        gold,
        items,
        xp,
        globals,
    } = spec.party;
    // The credentials below name the mods of the profile that the session
    // plays, where the mods that need Jedi Academy pause without it.
    let off = spec.force_stand_in
        || (spec.profile.as_deref()).is_some_and(|loaded| loaded.turns_off_jedi_academy());
    let profile = profile::for_session(spec.profile.as_ref(), jedi_academy_here(discovery), off)?;
    let active_rules = profile
        .as_ref()
        .map(|loaded| std::sync::Arc::clone(&loaded.rules))
        .unwrap_or_else(|| std::sync::Arc::new(rules::RuleBook::defaults()));
    let play_options = play::Options {
        aim: spec.aim,
        sim_blades: spec.sim_blades,
        guests: spec.guests,
        save: spec.save,
        followers,
        gold,
        items,
        xp,
        globals,
        made: spec.made.map(persona::Made::Desc),
        profile: profile.clone(),
        bake: spec.bake.clone(),
        combat_modes: spec.combat_modes.clone(),
        force_stand_in: spec.force_stand_in,
        ..net_play_options(spec.stage, spec.arrive, spec.moves, spec.seats, spec.sheet)
    };
    if let Some(save) = spec.save_id {
        campaign_host::check_space(save, campaign_host::flies(profile.as_deref()))?;
    }
    if campaign_host::has_universe(&play_options) {
        let settings =
            (spec.has_settings).then(|| settings::Settings::load().of_profile(profile.as_deref()));
        let own = own_host::Spec {
            joins: own_host::Joins::Players {
                seats: spec.seats,
                address: spec.address,
                password: spec.password,
                steam: spec.steam,
                relay: spec.relay,
                relay_url: spec.relay_url,
                allow_client_mods: spec.allow_client_mods,
                hides_ships: own_host::hides_ships(),
            },
            sheet: spec.sheet,
            conditions: spec.conditions,
            profile: profile.as_ref(),
            combat_modes: &spec.combat_modes,
            status: &|text| (spec.status)(text),
        };
        let from = (spec.save_id, settings.as_ref());
        return campaign_host::start(discovery, play_options, from, &own, spec.lobby, spec.status);
    }
    let socket = match spec.lobby {
        Some(open) => solo::Listening::Lobby(Box::new(open)),
        None => {
            let mut raw = listen_socket_for(spec.address, spec.steam, spec.seats)?;
            if spec.relay {
                raw = beside_relay(raw, true, spec.relay_url, spec.seats)?;
            }
            solo::Listening::Socket(Box::new(net::netem::Netem::new(raw, spec.conditions)))
        }
    };
    let mut loaded = play::load(discovery, &play_options)?;
    // Players must have this build and the data the world is built from:
    // the module's game, plus JA only when this session uses JA assets.
    let module_game = loaded
        .sim
        .lifecycle
        .as_ref()
        .and_then(|lifecycle| lifecycle.first.as_ref())
        .and_then(|first| Game::from_key(&first.game));
    let mut games: Vec<Game> = Vec::new();
    if !loaded.sim.level.odyssey_only() {
        games.push(Game::JediAcademy);
    }
    if let Some(game) = module_game {
        games.push(game);
    }
    let allow_client_mods = spec
        .allow_client_mods
        .unwrap_or_else(|| default_allow_client_mods(&loaded.sim.level));
    let (data, client_only_mods) =
        world_data_and_client_mods(discovery, &games, profile.as_deref(), spec.status)?;
    let advertised_client_mods = if allow_client_mods {
        client_only_mods.as_slice()
    } else {
        &[]
    };
    let credentials = solo::credentials_with_rules_and_client_mods(
        "host",
        data,
        &active_rules,
        advertised_client_mods,
    )
    .with_combat_modes(spec.combat_modes.mode_versions());
    if solo::dirty() {
        outln!(
            "a dirty build ({}): only the same dirty build can join",
            credentials.build
        );
    }
    if spec.password.is_some() {
        outln!("players need the password to join");
    }
    // Said once the stage is loaded and the credentials made, so whoever
    // waits for it (`cargo xtask duo`, `refusals`) joins a host that answers.
    outln!(
        "{} seats; guests play {}",
        spec.seats,
        match spec.guests {
            sim::Guests::Avatars => "a player each",
            sim::Guests::Companions => "the party's companions",
        }
    );
    let (address, split) = match &socket {
        solo::Listening::Socket(socket) => {
            let udp = socket.inner().udp_end();
            (
                udp.and_then(net::io::Udp::address),
                udp.is_some_and(net::io::Udp::split_stack),
            )
        }
        solo::Listening::Lobby(open) => (open.address(), false),
    };
    outln!(
        "listening on {}{}",
        address.map_or_else(|| spec.address.to_string(), |a| a.to_string()),
        if split { " (and IPv4 beside it)" } else { "" }
    );
    // A lobby where a guest plays the main character gives the host's own
    // player another seat than the first.
    if let solo::Listening::Lobby(open) = &socket {
        loaded.sim.seat = open.host_seat();
    }
    loaded.sim.net = sim_host::Net::Host(Box::new(solo::Listen {
        socket,
        credentials,
        join_key: spec.password.map(net::handshake::JoinKey::new),
        allow_client_mods,
    }));
    Ok(loaded)
}

/// `socket` with Steam beside it, friends told it hosts; as it was where
/// Steam is not running (or this build has none).
fn beside_steam(socket: net::io::Socket) -> net::io::Socket {
    #[cfg(feature = "steam")]
    match net::io::Steam::open(solo::clock()) {
        Ok(mut steam) => {
            steam.advertise();
            outln!(
                "Steam friends join from their friends list (or {})",
                net::steam_address(steam.id())
            );
            return socket.with_steam(steam);
        }
        Err(why) => outln!("{why}: players join by address"),
    }
    #[cfg(not(feature = "steam"))]
    outln!("no Steam in this build: players join by address");
    socket
}

/// `socket` with a STUN join-code room beside it (`io::Relay`). When `required`
/// is false (menu lobby), `KJK_RELAY=0` or signaling errors are logged without
/// blocking local hosting.
pub(crate) fn beside_relay(
    socket: net::io::Socket,
    required: bool,
    url_override: Option<&str>,
    seats: u8,
) -> Result<net::io::Socket, String> {
    #[cfg(feature = "relay")]
    {
        if !required && net::io::RelayConfig::disabled_by_env() {
            return Ok(socket);
        }
        let config = match net::io::RelayConfig::resolve(url_override) {
            Ok(cfg) => cfg,
            Err(why) if required => return Err(why),
            Err(_) => return Ok(socket),
        };
        let waker = socket.waker();
        match net::io::Relay::host(config, seats, solo::clock(), waker) {
            Ok(relay) => {
                let code = relay.code().to_string();
                outln!("join code: {code} (kjk join {code})");
                Ok(socket.with_relay(relay))
            }
            Err(why) if required => Err(why),
            Err(why) => {
                outln!("join-code signaling unavailable ({why}): players join by address");
                Ok(socket)
            }
        }
    }
    #[cfg(not(feature = "relay"))]
    {
        let _ = (url_override, seats);
        if required {
            Err("this build does not include join-code support (feature `relay`)".into())
        } else {
            Ok(socket)
        }
    }
}

/// The world data (`Fingerprint::world`) of each of `games` this machine
/// has, for a session's credentials: its world groups' files alone
/// (`world_fingerprint`). The fingerprint cache is used: the first time
/// hashes them (seconds on a fast disk, minutes on a slow one, which
/// `status` tells as it goes), later only what changed.
pub fn world_data(
    discovery: &vfs::Discovery,
    games: &[Game],
    status: &dyn Fn(String),
) -> Result<Vec<net::handshake::GameFingerprint>, String> {
    world_data_with_profile(discovery, games, None, status)
}

/// Like [`world_data`], opening matching installs with `profile` so active
/// virtual mod overlays are included in the shared `"profile"` fingerprint group.
pub fn world_data_with_profile(
    discovery: &vfs::Discovery,
    games: &[Game],
    profile: Option<&profile::LoadedProfile>,
    status: &dyn Fn(String),
) -> Result<Vec<net::handshake::GameFingerprint>, String> {
    world_data_and_client_mods(discovery, games, profile, status).map(|(data, _)| data)
}

/// Like [`world_data_with_profile`], also returning the active client-only mod
/// IDs from [`installs::Install::client_only_mods`] (or from `profile` directly
/// when the profile's game is not among `games`, such as on a duel stage).
pub fn world_data_and_client_mods(
    discovery: &vfs::Discovery,
    games: &[Game],
    profile: Option<&profile::LoadedProfile>,
    status: &dyn Fn(String),
) -> Result<(Vec<net::handshake::GameFingerprint>, Vec<String>), String> {
    let profiles: Vec<&profile::LoadedProfile> = profile.into_iter().collect();
    let (fingerprints, mut client_mods) = world_data_by_game(discovery, games, &profiles, status)?;
    let client_only_mods = profile
        .map(|loaded| {
            client_mods
                .remove(&loaded.profile.game)
                .unwrap_or_else(|| loaded.client_only_mods())
        })
        .unwrap_or_else(Vec::new);
    Ok((fingerprints, client_only_mods))
}

/// The name of `game` as players know it.
fn game_title(game: Game) -> &'static str {
    match game {
        Game::Kotor1 => "KOTOR",
        Game::Kotor2 => "KOTOR 2",
        Game::JediAcademy => "Jedi Academy",
    }
}

/// The client-only mod IDs of each game that opened with a profile.
pub type ClientModsByGame = std::collections::BTreeMap<Game, Vec<String>>;

/// The fingerprint of each of `games`, each opened with its own profile
/// among `profiles`, and the client-only mod IDs of each game that opened
/// with a profile.
pub fn world_data_by_game(
    discovery: &vfs::Discovery,
    games: &[Game],
    profiles: &[&profile::LoadedProfile],
    status: &dyn Fn(String),
) -> Result<(Vec<net::handshake::GameFingerprint>, ClientModsByGame), String> {
    let mut client_only_mods = std::collections::BTreeMap::new();
    let fingerprints = games
        .iter()
        .filter_map(|&game| discovery.get(game))
        .map(|install| {
            let started = std::time::Instant::now();
            let game = install.game;
            let matching_profile = profiles
                .iter()
                .copied()
                .find(|loaded| loaded.profile.game == game);
            let opened = match matching_profile {
                Some(loaded) => installs::open_with_profile(discovery, game, loaded, None),
                None => installs::open(discovery, game),
            }
            .map_err(|error| format!("{}: {error}", install.data_root.display()))?;
            if matching_profile.is_some() {
                client_only_mods.insert(game, opened.client_only_mods().to_vec());
            }
            // Told in tenths, so the loading screen shows it moving.
            let mut told = None;
            let mut progress = |done: u64, total: u64| {
                let tenth = (done * 10).checked_div(total).unwrap_or(10);
                if told != Some(tenth) {
                    told = Some(tenth);
                    bevy::log::info!(target: "session", game = game.key(), done, total, "checking the game data");
                    status(format!(
                        "Checking the {} game data (only the first time): {}%",
                        game_title(game),
                        tenth * 10
                    ));
                }
            };
            let print = vfs::fingerprint::world_fingerprint(
                game,
                &opened.index,
                &fingerprint_cache(game),
                &mut progress,
            )
            .map_err(|error| format!("fingerprinting {}: {error}", game.key()))?;
            if print.hashed > 0 {
                bevy::log::info!(
                    target: "session",
                    game = game.key(),
                    files = print.hashed,
                    seconds = started.elapsed().as_secs_f64(),
                    "hashed the game data (cached from now on)"
                );
                outln!(
                    "{}: hashed {} files of its data in {:.1} s (cached from now on)",
                    game.key(),
                    print.hashed,
                    started.elapsed().as_secs_f64()
                );
            }
            let world = opened.sim_world(&print);
            Ok(net::handshake::GameFingerprint {
                game: game.key().to_string(),
                digest: world.digest,
                groups: world.groups,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok((fingerprints, client_only_mods))
}

/// Who joins whom, and how.
pub struct JoinSpec<'a> {
    pub host: &'a str,
    pub name: &'a str,
    /// The host's join password, proved in the handshake.
    pub password: Option<&'a str>,
    pub conditions: net::netem::Conditions,
    pub moves: Option<&'a str>,
    pub sim_blades: bool,
    pub plan_delay: std::time::Duration,
    pub trace: Option<&'a std::path::Path>,
    /// The character that the player brings along, by quick creation: a class
    /// (a row of `classes.2da`), a player portrait and a name.
    pub made: Option<(u8, &'a str, &'a str)>,
    /// The same, but the main character of this save of the player.
    pub bring: Option<&'a str>,
    /// The token of a seat that the host keeps for this player (`own_host`).
    pub token: Option<u64>,
    /// A player's game: it joins with the seat token it kept for this host
    /// and keeps the one it is given (`seat_tokens`).
    pub remember: bool,
    /// Where what takes a while is told (the loading screen's line).
    pub status: &'a (dyn Fn(String) + Sync),
    /// The profiles that the join may play, at most one per game: the
    /// `--profile` file's, or each game's active profile. The game that the
    /// host plays decides which one plays. Without one for that game, the
    /// session plays no profile.
    pub profiles: Vec<std::sync::Arc<profile::LoadedProfile>>,
    /// Optional `--bake <folder>` override for baked lightmaps.
    pub bake: Option<std::path::PathBuf>,
    /// Built-in native combat modes compiled into this build.
    pub combat_modes: sim::CombatModeRegistry,
}

/// A joined session ready to run: the host answered, its stage loaded
/// here (the connection kept answered meanwhile).
pub fn join_session(
    discovery: &vfs::Discovery,
    spec: JoinSpec<'_>,
) -> Result<play::Loaded, String> {
    join_with(discovery, spec, None)
}

/// [`join_session`] for a player whose program has loaded a stage already. When the session
/// begins in `begun` with the same animations, it is not loaded again.
fn join_with(
    discovery: &vfs::Discovery,
    spec: JoinSpec<'_>,
    begun: Option<play::Loaded>,
) -> Result<play::Loaded, String> {
    // Every game this machine has: the host's check names the ones its
    // world needs. Each game is fingerprinted with its own profile.
    let games: Vec<Game> = discovery
        .installs
        .iter()
        .map(|install| install.game)
        .collect();
    let profiles: Vec<&profile::LoadedProfile> =
        spec.profiles.iter().map(|loaded| &**loaded).collect();
    let (mut data, client_mods) = world_data_by_game(discovery, &games, &profiles, spec.status)?;
    // A guest with stance sets names them, for a host under MDA that plays
    // stance sets to compare with its own. Skip when JA is absent.
    if discovery.get(Game::JediAcademy).is_some() && stance_sets::wanted() {
        (spec.status)("Reading the Movie Duels stance sets".to_string());
        let (anims, _) = stage::anims(discovery);
        if let Some(sets) = anims.stances().filter(|sets| !sets.is_empty()) {
            data.push(net::handshake::GameFingerprint {
                game: net::wire::STANCE_GAME.to_string(),
                digest: sets.base_digest(),
                groups: Vec::new(),
            });
        }
    }
    // The host's game is not known before it answers. The guest offers the
    // rules and client-only mods of each profile in turn, and then those of
    // no profile, until the host takes one.
    let mods = |loaded: &std::sync::Arc<profile::LoadedProfile>,
                client_mods: &ClientModsByGame,
                data: &[net::handshake::GameFingerprint]| {
        let game = loaded.profile.game;
        net_join::ProfileMods {
            loaded: std::sync::Arc::clone(loaded),
            data: (data.iter().find(|data| data.game == game.key())).cloned(),
            client_mods: (client_mods.get(&game).cloned())
                .unwrap_or_else(|| loaded.client_only_mods()),
        }
    };
    let here = jedi_academy_here(discovery);
    let mut profiles = Vec::new();
    for loaded in &spec.profiles {
        let mut lists = vec![mods(loaded, &client_mods, &data)];
        // A mod that needs Jedi Academy plays only in a session with Jedi
        // Academy, and the host decides that. The guest offers such a
        // profile with those mods and without them.
        if loaded.needs_jedi_academy && here.is_on() {
            let other = if loaded.jedi_academy.is_on() {
                here.turned_off()
            } else {
                here
            };
            let other = loaded.with_jedi_academy(other)?;
            let (changed, client_mods) =
                world_data_by_game(discovery, &[other.profile.game], &[&other], spec.status)?;
            lists.push(mods(&other, &client_mods, &changed));
        }
        profiles.push(lists);
    }
    let mut ways = net_join::join_ways(&profiles, data);
    // A server without the files of a game compares only the mods.
    for way in &mut ways {
        let Some(loaded) = &way.profile else {
            continue;
        };
        let game = loaded.profile.game;
        if discovery.get(game).is_none() {
            continue;
        }
        let install = installs::open_with_profile(discovery, game, loaded, None)?;
        if let Some(mods) = install.same_mods()? {
            way.data.push(net::handshake::GameFingerprint {
                game: net::wire::SERVER_MODS.to_string(),
                digest: mods.digest(),
                groups: Vec::new(),
            });
        }
    }
    let credentials = |way: &net_join::JoinWay| {
        let own = solo::credentials_with_rules_and_client_mods(
            spec.name,
            way.data.clone(),
            &way.rules,
            &way.client_mods,
        );
        net::handshake::Credentials {
            reconnect: spec.token,
            ..own.with_combat_modes(spec.combat_modes.mode_versions())
        }
    };
    (spec.status)(format!("Connecting to {}", spec.host));
    if solo::dirty() {
        outln!(
            "a dirty build ({}): only the same dirty build can host",
            crate::build_stamp().git_sha
        );
    }
    let (mut joining, accepted) = net_join::peer(spec.host)
        .and_then(|address| {
            let key = spec.password.map(net::handshake::JoinKey::new);
            net_join::connect_with_ways(
                address,
                &ways,
                &credentials,
                key,
                spec.conditions,
                spec.remember,
            )
        })
        .map_err(|error| format!("join: {error}"))?;
    use net::session::cells_msg::CellPlace;
    let place = match &joining.begins {
        net_join::Begins::Module(install) => Ok(install),
        net_join::Begins::Stage(name) => Err(name.clone()),
        // A record is a stage. The host of a ship's inside sends none that a game can load.
        net_join::Begins::Cell(_, place) => match place.files() {
            Some(CellPlace::Module(install)) => Ok(install),
            Some(CellPlace::Record(name)) => Err(name.clone()),
            Some(CellPlace::Space { .. } | CellPlace::Inside { .. }) | None => {
                return Err(net_cells::CANNOT_LOAD.into());
            }
        },
    };
    let (stage, arrive, seats, players, announced) = match place {
        Ok(install) => {
            let request = net_join::planned(install);
            let players = Some(request.players);
            let game = Game::from_key(&install.game);
            (
                request.module,
                request.arrival,
                request.seats,
                players,
                game,
            )
        }
        Err(stage) => (stage, None, joining.seats, None, None),
    };
    // The session plays the profile of the host's game, with the mods that
    // need Jedi Academy exactly when the host's session has Jedi Academy.
    // The host must agree with those mods.
    let host = net_join::HostSession {
        game: announced,
        ja_assets: joining.ja_assets,
        allow_client_mods: joining.allow_client_mods,
    };
    let way = net_join::way_for(&ways, &host, accepted);
    if !net_join::checked(&ways, way, &host, accepted) {
        let game = announced.or(ways[way].game).map_or("this game", game_title);
        return Err(format!(
            "join: the host plays {game} with other mods than your active {game} profile. Make that profile's mods match the host's mods, or switch to a profile without mods, and join again."
        ));
    }
    let profile = ways[way].profile.clone();
    // The areas of the stations have airlocks in a world with flights, and the level has to be that
    // of the host. The mods of the profile say whether ships fly in a campaign. A server has flights
    // without a mod too.
    let is_in_space = match &joining.begins {
        net_join::Begins::Cell(cell, place) => {
            server_port::cells::is_area(*cell) || matches!(place, CellPlace::Space { .. })
        }
        net_join::Begins::Module(_) | net_join::Begins::Stage(_) => false,
    };
    let loads = match is_in_space && stage::is_area(&stage) {
        true => format!("{}{stage}", stage::IN_SPACE),
        false => stage.clone(),
    };
    joining.set_rules(std::sync::Arc::clone(&ways[way].rules));
    outln!("joined as seat {}: loading {stage}", joining.seat.0);
    joining.plan_delay = spec.plan_delay;
    // The net thread keeps the connection answered while the stage loads;
    // the host's snapshots carry the players' sheets.
    let options = play::Options {
        aim: None,
        trace: spec.trace,
        sim_blades: spec.sim_blades,
        profile,
        bake: spec.bake,
        combat_modes: spec.combat_modes,
        force_stand_in: !joining.ja_assets,
        ..net_play_options(
            &loads,
            arrive.as_deref(),
            spec.moves,
            seats.max(1),
            sim::combat::Sheet::dev_soldier(),
        )
    };
    // Without stance sets when the host plays none (Classic-only session,
    // under JA's rules, or under MDA without Movie Duels), so the fighters
    // here stand in no set as the host's do.
    let sets = joining.stances && joining.ja_assets;
    let guest = play::Guest { players };
    let is_begun = |here: &play::Loaded| {
        let first = here
            .sim
            .lifecycle
            .as_ref()
            .and_then(|own| own.first.as_ref());
        let has_sets = (here.sim.level.anims().stances()).is_some_and(|sets| !sets.is_empty());
        first.is_some_and(|first| {
            first.module.eq_ignore_ascii_case(&stage)
                && Some(first.players) == players
                && first.seats == seats
        }) && here.view.seats >= joining.seats
            && has_sets == sets
            && here.sim.level.odyssey_only() != joining.ja_assets
    };
    let mut loaded = match begun.filter(is_begun) {
        Some(begun) => begun,
        None => play::load_joined(discovery, &options, Some(guest), sets, joining.seats)?,
    };
    if spec.made.is_some() || spec.bring.is_some() {
        let level = &loaded.sim.level;
        let is_only = level.session_rules().guests == sim_core::campaign::GuestPlays::Character;
        let own = |resolver: &vfs::resolver::Resolver| {
            if let Some(save) = spec.bring {
                let own = own_character::of_save(save, level, resolver)?;
                return Ok(Some(own_character::Brought::old(own, is_only)));
            }
            let made = spec
                .made
                .map(|made| persona::guest(level, resolver, joining.seat, made));
            let made = made.transpose()?;
            Ok(made.map(|made| own_character::Brought::new(made, is_only)))
        };
        let brought = match &loaded.sim.lifecycle {
            Some(lifecycle) => lifecycle.installer.base_resolver().and_then(own),
            None => {
                viewer::resolver(discovery, Game::Kotor1, None).and_then(|resolver| own(&resolver))
            }
        };
        joining.brought = brought.map_err(|error| format!("join: your character: {error}"))?;
    }
    loaded.sim.net = sim_host::Net::Join(Box::new(joining));
    Ok(loaded)
}

/// How the player sees a session with a host of its own ([`own_host_session`]).
pub struct OwnView<'a> {
    pub sim_blades: bool,
    pub trace: Option<&'a std::path::Path>,
    /// The player's character by quick creation, as in [`JoinSpec::made`].
    pub made: Option<(u8, &'a str, &'a str)>,
    /// What the player has from the beginning.
    pub outfit: by_hand::Outfit<'a>,
    pub bake: Option<std::path::PathBuf>,
}

/// Starts a host inside of this program (`own_host`) and joins it. The host ends with the
/// session.
pub fn own_host_session(
    discovery: &vfs::Discovery,
    spec: &own_host::Spec<'_>,
    view: OwnView<'_>,
    status: &(dyn Fn(String) + Sync),
) -> Result<play::Loaded, String> {
    let host = own_host::OwnHost::start(discovery, spec, view.outfit)?;
    let address = host.address().to_string();
    let join = JoinSpec {
        sim_blades: view.sim_blades,
        trace: view.trace,
        made: view.made,
        bake: view.bake,
        ..own_host::joins((&address, host.token()), spec, status)
    };
    join_own_host(discovery, join, None, host)
}

/// Joins `host`, which runs inside of this program and ends with the session. `here` is what the
/// program has loaded already, if anything ([`join_with`]).
fn join_own_host(
    discovery: &vfs::Discovery,
    join: JoinSpec<'_>,
    here: Option<play::Loaded>,
    host: own_host::OwnHost,
) -> Result<play::Loaded, String> {
    let mut loaded = join_with(discovery, join, here)?;
    if let sim_host::Net::Join(joining) = &mut loaded.sim.net {
        joining.own_host = Some(host);
    }
    Ok(loaded)
}

/// Each found install with its fingerprint, when the fingerprint cache
/// already covers it (a run never hashes gigabytes before it starts), and
/// how long opening it took (`installs`).
pub fn games_manifest(discovery: &vfs::Discovery) -> serde_json::Value {
    let games: Vec<serde_json::Value> = discovery
        .installs
        .iter()
        .map(|found| {
            let install = installs::open(discovery, found.game).ok();
            let opened = install.as_ref().map(|install| {
                serde_json::json!({ "index_ms": install.index_ms, "base_ms": install.base_ms() })
            });
            serde_json::json!({
                "game": found.game.key(),
                "root": found.root.display().to_string(),
                "fingerprint": install.as_ref().and_then(|install| install.fingerprint()).map(|print| &print.digest),
                "opened": opened,
            })
        })
        .collect();
    serde_json::Value::Array(games)
}

/// The install fingerprints' cache, in the store every worktree shares (else
/// this checkout's artifacts).
pub fn fingerprint_cache(game: Game) -> std::path::PathBuf {
    let name = format!("{}.tsv", game.key());
    match store_verbs::opened() {
        Ok(store) => store.named("cache/fingerprint", &name),
        Err(_) => crate::run_files::artifacts()
            .join("cache/fingerprint")
            .join(name),
    }
}

/// K1's install indexed, where this machine has it: what the probes on
/// K1's own data open (`k1_open`).
#[cfg(feature = "probes")]
pub fn k1_index() -> Option<vfs::DirIndex> {
    discover()
        .get(vfs::Game::Kotor1)
        .and_then(|install| vfs::DirIndex::of_install(install).ok())
}

/// K1's resources in `index`, with `module`'s archives where one is named.
#[cfg(feature = "probes")]
pub fn k1_open(
    index: &vfs::DirIndex,
    module: Option<&str>,
) -> Result<vfs::resolver::Resolver, String> {
    use vfs::resolver::{Resolver, TextureQuality};
    Resolver::open(vfs::Game::Kotor1, index, module, TextureQuality::High)
        .map_err(|error| format!("{module:?}: {error:?}"))
}

/// K1's install, without a module, where this machine has it.
#[cfg(feature = "probes")]
pub fn k1_resolver() -> Option<vfs::resolver::Resolver> {
    k1_index().and_then(|index| k1_open(&index, None).ok())
}

/// The installs this machine has. Variables come from the environment first,
/// then the folders the player chose in the setup (`setup`, kept in the
/// settings; `ja.mod` stands for `KJK_JA_MOD`), then `.env` in the working
/// directory, then `default_var`.
pub fn discover() -> vfs::Discovery {
    discover_with(default_var)
}

/// The installs as a player's build finds them, whatever this build is. The
/// Steam Workshop items are read unless `KJK_WORKSHOP` says otherwise. The
/// lighting download is stamped over these files, because they are the
/// files a player's game reads.
pub fn discover_as_player() -> vfs::Discovery {
    discover_with(|_| None)
}

/// Environment variable (`KJK_NO_JA=1`) and CLI flag (`--no-ja`) that hides
/// any local Jedi Academy install so the session runs strictly in JA-free
/// Classic KOTOR mode.
pub const NO_JA_VAR: &str = "KJK_NO_JA";

/// Whether `--no-ja` / `KJK_NO_JA=1` is active for this process.
pub fn no_ja_enabled() -> bool {
    std::env::var(NO_JA_VAR).is_ok_and(|value| {
        let v = value.trim();
        v == "1"
            || v.eq_ignore_ascii_case("true")
            || v.eq_ignore_ascii_case("yes")
            || v.eq_ignore_ascii_case("on")
    })
}

/// The state of Jedi Academy on this computer, whose games are `discovery`.
/// `--no-ja` turns it off, so that a mod that needs it says so. A profile can
/// turn it off too ([`vfs::profile::Profile::jedi_academy`]).
pub fn jedi_academy_here(discovery: &vfs::Discovery) -> JediAcademy {
    if no_ja_enabled() {
        return JediAcademy::Off;
    }
    JediAcademy::installed(discovery.get(Game::JediAcademy).is_some())
}

/// Reads a variable about the installs from the environment, the player's
/// choice or the `.env` file, in this order.
fn install_var() -> impl Fn(&str) -> Option<String> {
    let chosen = settings::chosen_installs();
    let env_file = dotenv::load(Path::new(".env"));
    move |name| {
        std::env::var(name)
            .ok()
            .or_else(|| chosen.get(name).cloned())
            .or_else(|| env_file.get(name).cloned())
    }
}

/// The variables with which another process finds the same installs as this
/// one, whatever its settings and its working folder are.
pub fn install_vars() -> Vec<(&'static str, String)> {
    let var = install_var();
    let names = Game::ALL.into_iter().map(Game::env_var);
    names
        .chain([vfs::JA_MOD_VAR, vfs::WORKSHOP_VAR])
        .filter_map(|name| Some((name, var(name)?)))
        .collect()
}

/// The installs, with `default` for a variable that nothing else sets.
fn discover_with(default: impl Fn(&str) -> Option<String>) -> vfs::Discovery {
    let var = install_var();
    let mut discovery = vfs::discover(|name| var(name).or_else(|| default(name)));
    if no_ja_enabled() {
        discovery
            .installs
            .retain(|install| install.game != Game::JediAcademy);
        discovery
            .refusals
            .retain(|refusal| refusal.game != Game::JediAcademy);
    }
    discovery
}

/// What a variable nothing sets is. The Steam Workshop items are the
/// player's build's (`cargo xtask dist`, without `checks` or `probes`): a
/// build with the verbs that check plays the game folders alone, as the
/// approved tests do, so a chain's or sweep's answer does not depend on what
/// a machine is subscribed to. `KJK_WORKSHOP=on` gives such a build the items.
fn default_var(name: &str) -> Option<String> {
    (cfg!(feature = "checks") && name == vfs::WORKSHOP_VAR).then(|| "off".to_string())
}
