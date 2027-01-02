//! `kjk`, the command line (the binary, `kjk.rs`, calls [`run`]), the verbs
//! that check and measure, and the playthroughs; the window and everything
//! it plays is the game's (`kjk_game`, `crates/game`). The library has two
//! other doors, both for the approved tests: [`rig_measure`], the skeleton
//! probes' measures without a window (`timeline_jolt_ceilings`), and
//! `probes` (with the `probes` feature, off by default), the
//! weather's and the emitters' checks.

// `outln!`, `println!` for piped output.
#[macro_use]
extern crate outln;

#[cfg(all(
    not(debug_assertions),
    not(feature = "combat-action"),
    not(feature = "combat-rtwp"),
    not(feature = "editor_tools"),
))]
compile_error!(
    "release builds of launcher require at least one combat feature (`combat-action` or `combat-rtwp`), unless `editor_tools` is enabled"
);

// The saber animation audit's frames and checks, public for the approved
// test `anim_audit_checks`.
pub mod anim_audit;
pub mod child_run;
// The commands that take the most flags, each with its own: a new flag
// touches its command's file alone.
mod bark_trunks_cli;
pub mod cli_bake;
mod cli_host;
mod cli_join;
mod cli_manager;
pub mod cli_mdl;
pub mod cli_mod;
mod cli_mod_audit;
mod cli_mod_drive;
mod cli_mod_fight;
pub mod cli_mod_pkg;
mod cli_mod_records;
pub mod cli_mod_wasm;
mod cli_play;
mod cli_profile;
pub mod cli_save;
mod commands_verb;
mod coop_digests;
mod distance_cli;
mod floor_bake_cli;
mod floor_unwrap;
mod golden_verbs;
mod hanging_bake_cli;
mod headless_net;
mod impostor_bake_cli;
mod installs_report;
mod levels;
mod lighting_verbs;
mod loose_args;
mod mod_checks;
pub mod mod_find;
pub mod mod_guide;
mod mod_letters;
pub mod mod_making;
mod mod_names;
pub mod mod_pictures;
mod mod_places;
pub mod mod_preview;
pub mod mod_reports;
pub mod mod_scene;
pub mod mod_templates;
pub mod mod_tools;
pub mod mod_trial;
pub mod mod_try;
pub mod model_numbers;
#[cfg(feature = "probes")]
pub mod probes;
mod report_verbs;
mod resources;
pub mod rig_measure;
mod rock_seams_cli;
mod room_export;
pub mod room_part;
mod rules_page;
#[cfg_attr(not(feature = "editor_tools"), allow(dead_code))]
mod script_try;
mod show;
mod sky_ships_cli;
pub mod speed_try;
#[cfg_attr(not(feature = "editor_tools"), allow(dead_code))]
mod talk_run;
mod texture_export;
mod wall_bake_cli;
mod wall_room_cli;

/// Declares modules built with the `checks` feature (on by default, and
/// implied by `probes`): headless playthroughs, the campaign chain, and what
/// they share with the checking verbs.
macro_rules! checks {
    ($($name:ident),* $(,)?) => {
        $(
            #[cfg(feature = "checks")]
            #[cfg_attr(not(feature = "probes"), allow(dead_code))]
            mod $name;
        )*
    };
}

checks!(chain, motion, playthrough);

/// Declares modules built with the `editor_tools` feature, which the
/// `probes` feature takes in: the two verbs the level editor runs
/// (`editor_tools`) and what they use.
/// A build without `probes` uses only the two verbs of these modules, and
/// not what they share with the other checking verbs.
macro_rules! tools {
    ($($name:ident),* $(,)?) => {
        $(
            #[cfg(feature = "editor_tools")]
            #[cfg_attr(not(feature = "probes"), allow(dead_code))]
            mod $name;
        )*
    };
}

tools!(
    collision_audit,
    collision_verbs,
    detail_bake,
    editor_tools,
    room_light_fit,
    room_lights,
);

/// Declares modules built only with the `probes` feature.
macro_rules! probes {
    ($($name:ident),* $(,)?) => {
        $(#[cfg(feature = "probes")] mod $name;)*
    };
}

// cargo fmt does not follow modules declared through a macro, so new
// probe modules are declared one by one.
#[cfg(feature = "probes")]
mod classic_force_probes;
#[cfg(feature = "probes")]
mod doorway_pictures;
#[cfg(feature = "probes")]
mod grapple_probes;
#[cfg(feature = "probes")]
mod gui_catalogue;
#[cfg(feature = "probes")]
mod gui_monkey;
#[cfg(feature = "probes")]
mod gui_verbs;
#[cfg(feature = "probes")]
mod mod_check_probes;
#[cfg(feature = "probes")]
mod mod_event_probes;
#[cfg(feature = "probes")]
mod net_host_space_probes;
#[cfg(feature = "probes")]
mod power_registry_probes;
#[cfg(feature = "probes")]
mod saber_styles_probes;
#[cfg(feature = "probes")]
mod sample_mods;
#[cfg(feature = "probes")]
mod server_areas_probes;
#[cfg(feature = "probes")]
mod server_trial;
#[cfg(feature = "probes")]
mod sith_bleed_probes;
#[cfg(feature = "probes")]
mod space_pictures;
#[cfg(feature = "probes")]
mod space_probes;
#[cfg(feature = "probes")]
mod trace_m4;

// The verbs that check and measure rather than play (`verbs`), and what
// only they use.
probes!(
    ai_verbs,
    balance_verbs,
    bench,
    boss_verbs,
    brawl_verbs,
    clips,
    collision_ja,
    collision_probes,
    combat_verbs,
    coop_fight_verbs,
    creation_probes,
    damage_verbs,
    decompile_verbs,
    dialogue_verbs,
    duel_lag_verbs,
    duel_verbs,
    effects_verbs,
    encounter_verbs,
    equip_verbs,
    feats_verbs,
    fight_routines_verbs,
    force_verbs,
    game_sweep,
    grenades_verbs,
    impact_verbs,
    inventory_verbs,
    item_text_probes,
    items_verbs,
    journal_verbs,
    kotor1_level_50_probes,
    kotor2_feats_probes,
    kotor2_powers_probes,
    lag_verbs,
    launch_report,
    levels_verbs,
    lifecycle_verbs,
    lock_census,
    loot_verbs,
    materials,
    merchant_verbs,
    move_verbs,
    nav_scorecard,
    nav_verbs,
    net_bandwidth_verb,
    net_cells_verb,
    net_codec_verb,
    net_feel_verb,
    net_host_cells_verb,
    net_host_space_verb,
    net_margins_verb,
    net_session_verb,
    net_verbs,
    original_verbs,
    pace_verbs,
    party_verbs,
    probe,
    real_mods_probes,
    remote_census,
    light_kinds,
    lighting_pack,
    lighting_sweep,
    routines_verbs,
    rows_by_label_probes,
    saber_verbs,
    saves_verbs,
    scene_check,
    scene_sweep,
    scenes,
    script_feat_probes,
    script_verbs,
    security_verbs,
    seated_probes,
    sim_probes,
    sim_verbs,
    skeleton_probe,
    specials_verbs,
    stealth_verbs,
    sweep_verbs,
    talk_walk_probes,
    tour,
    trace_verbs,
    traps_verbs,
    ute_encounter_probes,
    verbs,
    water_inventory,
    worked_verbs,
    workbench_probes,
    xp_verbs,
);

// The parts of the command line that need no game (`crates/headless_verbs`),
// by the paths they had here (`crate::run_folder`).
#[cfg(feature = "checks")]
use headless_verbs::fights;
pub use headless_verbs::mod_time;
#[cfg(feature = "probes")]
use headless_verbs::{check, formats, scene_log, speaker_census};
use headless_verbs::{mod_sharing, mod_template_art, run_folder};

// The game's modules and session builders the CLI and the verbs name, by
// their paths here (`crate::scene`, `crate::discover`) as before the split;
// the second list only the verbs and probes name.
use game_render::runtime;
#[cfg(feature = "probes")]
use game_render::{fx_looks, own_fx, weather};
use kjk_game::{
    ByHandParty, HostSpec, JoinSpec, by_hand, discover, fingerprint_cache, games_manifest,
    host_session, import_verbs, installs, join_session, launch_times, lifecycle, modules,
    movie_verbs, net_join, netem_conditions, persona, play, play_view, rig_timeline, run_files,
    save_view, scene, session_flow, setup, store_verbs, viewer, viewer_ja, viewer_rig,
};
#[cfg(feature = "probes")]
use kjk_game::{
    acting, alignment_look, character, dangly, fight_rooms, light_probes, model_fx, net_feel,
    pazaak_view, script_fx, shadows, sim_host, skeleton, sound, weapons,
};
#[cfg(feature = "checks")]
use kjk_game::{cast, minigame_bot, stage, transcript};

// The game's light probes, which the bake reads (`detail_bake`). With the
// verbs (`probes`), the list above names them.
#[cfg(all(feature = "editor_tools", not(feature = "probes")))]
use kjk_game::light_probes;

// What the playthroughs and verbs share with `kjk play` (they take the root's names).
#[cfg(feature = "checks")]
use cli_play::player_sheet;
#[cfg(feature = "probes")]
use {
    cli_host::parse_seats,
    cli_play::{ByHand, parse_made},
};

use std::process::ExitCode;

use bevy::app::AppExit;
use clap::{Parser, Subcommand};
use vfs::{DirIndex, Game, Source};

#[derive(Parser)]
#[command(name = "kjk", about = "kjk: KOTOR worlds with Jedi Academy combat")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    /// Commands to run, e.g. 'wait 30f; screenshot first; quit'
    #[arg(long)]
    cmds: Option<String>,
    /// Run without a window, rendering into an off-screen image
    #[arg(long)]
    headless: bool,
    /// Open on the save with this id (`quick`, `0001`, a chain's `k1-03`,
    /// ...), as the main menu would load it
    #[arg(long)]
    load: Option<String>,
    /// Open the main menu of this game, k1 or tsl, and not that of the game
    /// played last
    #[arg(long, value_parser = parse_kotor, conflicts_with = "load")]
    game: Option<Game>,
    /// Open on the main menu without the logos: a game left for it
    /// (`session_flow::restart_into_menu`)
    #[arg(long, hide = true)]
    back_to_menu: bool,
    /// What the main menu says on opening: why a game left for it (a
    /// session that ended, `session_flow::back_to_menu_saying`)
    #[arg(long, hide = true)]
    notice: Option<String>,
    /// Headless frame size, e.g. 1600x1200 (default 1280x720)
    #[arg(long, global = true, value_parser = parse_size)]
    size: Option<(u32, u32)>,
    /// Open the ways the games keep sealed that playtests go back through
    /// (`data/links`, e.g. the Starboard Section's door back to the Command
    /// Module); every machine of a session passes it alike
    #[arg(long, global = true)]
    playtest_links: bool,
    /// Play no sound (the settings' volumes are kept, not changed);
    /// `KJK_MUTE=1` does the same
    #[arg(long, global = true)]
    mute: bool,
    /// Skip the startup splash screen; `KJK_NO_SPLASH=1` does the same
    #[arg(long, global = true)]
    no_splash: bool,
    /// Hide any local Jedi Academy install and run strictly in Classic KOTOR
    /// mode; `KJK_NO_JA=1` does the same
    #[arg(long, global = true)]
    no_ja: bool,
    /// Light this run as classic, enhanced or baked (Enhanced Lightmaps),
    /// whatever the options' Lighting holds. The options are not changed.
    /// `KJK_LIGHTING` does the same
    #[arg(long, global = true, value_parser = kjk_game::rolloff::LIGHTING_VALUES)]
    lighting: Option<String>,
    /// Open in a window of the default size: the settings' screen
    /// resolution put back (when a display setting stops the game starting)
    #[arg(long, global = true)]
    reset_display: bool,
    /// Use this profile (`profiles/<name>.toml`) with its mods and its rules
    #[arg(long, global = true)]
    profile: Option<std::path::PathBuf>,
    /// Load a single area's baked lightmaps from this folder in place of mod
    /// bakes and the official lighting download
    #[arg(long, global = true)]
    bake: Option<std::path::PathBuf>,
}

/// The game of `--game`.
fn parse_kotor(text: &str) -> Result<Game, String> {
    (Game::from_key(text))
        .filter(|game| *game != Game::JediAcademy)
        .ok_or("write k1 for KOTOR, or tsl for KOTOR II".into())
}

impl Cli {
    /// Whether this is a plain start: the program opens its window, with no
    /// script and no save, and not on the way back from a game.
    fn plain_start(&self) -> bool {
        self.command.is_none()
            && self.cmds.is_none()
            && !self.headless
            && !self.back_to_menu
            && self.load.is_none()
            && !session_flow::skips_logos()
    }
}

fn parse_size(text: &str) -> Result<(u32, u32), String> {
    let (width, height) = text
        .split_once('x')
        .ok_or("use WIDTHxHEIGHT, e.g. 1600x1200")?;
    let number = |part: &str| {
        part.parse::<u32>()
            .ok()
            .filter(|n| (16..=8192).contains(n))
            .ok_or(format!("{part}: a size from 16 to 8192"))
    };
    Ok((number(width)?, number(height)?))
}

#[derive(Subcommand)]
enum Command {
    /// Find the KOTOR 1, TSL and Jedi Academy installs and report them.
    Games,
    /// The game folders kjk finds and whether ffmpeg is there, for the
    /// launcher. Opens no window and writes nothing.
    Installs {
        /// Print one JSON object on one line
        #[arg(long)]
        json: bool,
        /// Check one folder for a game instead: `--check k1 <folder>`
        #[arg(long, num_args = 2, value_names = ["GAME", "FOLDER"])]
        check: Option<Vec<String>>,
    },
    /// Compile, unpack, validate, and convert Odyssey `.mdl`/`.mdx`/`.tpc` models. Opens no window.
    Mdl {
        #[command(subcommand)]
        cmd: cli_mdl::MdlCommand,
    },
    /// Make files from a model that a game needs, such as the shape of a station.
    /// Opens no window.
    Bake {
        #[command(subcommand)]
        cmd: cli_bake::BakeCommand,
    },
    /// Manage the player's mods and profiles, and scaffold, validate, pack,
    /// sign, verify and test mods. Opens no window.
    Mod {
        #[command(subcommand)]
        cmd: cli_mod::ModCommand,
    },
    /// Inspect and migrate `.kjkv` save files. Opens no window.
    Save {
        #[command(subcommand)]
        cmd: cli_save::SaveCommand,
    },
    /// Inspect and verify mod profiles and install purity. Opens no window.
    Profile {
        #[command(subcommand)]
        cmd: cli_profile::ProfileCommand,
    },
    /// Every console command (`docs/CONSOLE.md`): its usage, the other
    /// names it is accepted by and its help. Opens no window.
    Commands {
        /// Print the table as JSON, one object for each command
        #[arg(long)]
        json: bool,
    },
    /// Turn every module (or one, dumped in full) into the module IR.
    Modules {
        /// k1 or tsl
        game: String,
        /// A module, e.g. end_m01aa; all modules when left out
        module: Option<String>,
    },
    /// List resources after precedence, with the layer each one comes from.
    Ls {
        /// k1, tsl or ja
        game: String,
        /// `resref.ext` pattern; `*` and `?` are wildcards
        pattern: Option<String>,
        /// Also load this module's archives, e.g. end_m01aa
        #[arg(long)]
        module: Option<String>,
        /// Only list resources that hide the same name in a lower layer, and
        /// compare the bytes of each hidden copy with the winner
        #[arg(long)]
        shadowed: bool,
    },
    /// Jedi Academy's sabers after precedence (every `ext_data/sabers/*.sab`
    /// block, its mod folder's too): name, file, hilt model, blades,
    /// lengths and colours; the names a `saber.hilt.*` setting can give.
    Sabers {
        /// Name pattern; `*` and `?` are wildcards
        pattern: Option<String>,
    },
    /// Digest the game data of each install (or one), for comparing machines.
    Fingerprint {
        /// k1, tsl or ja; all found installs when left out
        game: Option<String>,
        /// Hash every file instead of trusting the per-file cache
        #[arg(long)]
        no_cache: bool,
    },
    /// Print a resolved GFF (as a tree) or 2DA (as rows).
    Show {
        /// k1 or tsl
        game: String,
        /// `resref.ext`, e.g. m01aa.are
        resource: String,
        #[arg(long)]
        module: Option<String>,
    },
    /// The wiki for playtesters: every rule the engine plays by (the
    /// rulebook, `data/rules/`) and the game's own weapons, items, powers,
    /// feats, skills and classes as the engine reads them, each with the
    /// rules that shape it, on one searchable page
    /// (`kjk-artifacts/rules/<game>/index.html`, and `codex.json`).
    Rules {
        /// k1 or tsl
        game: String,
        /// The folder to write into, else `kjk-artifacts/rules/<game>`
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
    /// Open a module's entry area: every room at its layout position.
    Module {
        /// k1 or tsl
        game: String,
        /// Module, e.g. end_m01aa
        module: String,
        /// Commands to run, e.g. 'camera 20 20 1.5 90 0; screenshot; quit'
        #[arg(long)]
        cmds: Option<String>,
        #[arg(long)]
        headless: bool,
    },
    /// Draw the pictures of `kjk mod preview`, which starts this command as a
    /// second process.
    #[command(hide = true)]
    DrawPreview {
        /// The folder with the job.
        folder: std::path::PathBuf,
    },
    /// Run the game for `kjk mod try`, which starts this command as another
    /// process.
    #[command(hide = true)]
    RunTrial {
        /// The folder with the job.
        folder: std::path::PathBuf,
        /// Which of the trial's runs this is, from 0.
        run: usize,
    },
    /// Open a model in the viewer (takes --cmds and --headless like a run).
    View {
        /// k1, tsl or ja
        game: String,
        /// Model resref, without extension (for ja: a path such as
        /// models/players/kyle/model.glm, or a level such as
        /// maps/t1_sour.bsp)
        model: String,
        #[arg(long)]
        module: Option<String>,
        /// k1 or tsl: the name of one clip of the model or of its
        /// supermodels, e.g. cut013w, played in a loop. ja: an
        /// animation.cfg sequence to loop, e.g. BOTH_STAND1, or several,
        /// comma-separated, played in turn
        #[arg(long)]
        clip: Option<String>,
        /// k1 or tsl: the model whose clip `--clip` names, when it is not
        /// the viewed model or one of its supermodels. A cutscene's
        /// stunt model holds the clips of a character that is drawn by
        /// another model, e.g. `--clip-from m44aa_c02_char02` on
        /// `n_darthmalak`. The clip's tracks move the nodes of the viewed
        /// model that have the same names
        #[arg(long, requires = "clip")]
        clip_from: Option<String>,
        /// k1 or tsl: the share of its own speed that the clip plays at,
        /// e.g. 0.25 for a quarter. A recording's frames follow it too
        #[arg(long, default_value_t = 1.0)]
        slow: f32,
        #[command(flatten)]
        loose: loose_args::LooseArgs,
        /// ja: a saber for the right hand, e.g. single_1
        #[arg(long)]
        saber: Option<String>,
        /// Commands to run, e.g. 'wait 30f; screenshot; quit'
        #[arg(long)]
        cmds: Option<String>,
        #[arg(long)]
        headless: bool,
    },
    /// A skeleton probe: a JA saber combo on a KOTOR character.
    /// `a` retargets JA's clips onto KOTOR's skeleton, `b` skins the KOTOR
    /// character onto JA's skeleton, `c` plays a KOTOR clip before `a`.
    Rig {
        /// a, b or c
        probe: String,
        /// k1 or tsl: the game that the body and the head come from
        #[arg(long, default_value = "k1")]
        game: String,
        /// KOTOR body model
        #[arg(long, default_value = "p_carthbb")]
        body: String,
        /// KOTOR head model
        #[arg(long, default_value = "p_carthh")]
        head: String,
        /// JA sequences, comma-separated (default: a medium-style combo), or
        /// a timeline: `showcase` (draw, walk, run, a swing on the run, the
        /// combo, run back, jump, put away), `acrobatics` (crouch, rolls,
        /// force jump, flips), `specials`, `defense`, `force`, `staff`,
        /// `dual`, `reactions`, `melee`, `styles`, `gestures`, `look`
        /// (looking about, strafing, running every way)
        #[arg(long, default_value = viewer_rig::COMBO)]
        moves: String,
        /// JA saber, from ext_data/sabers
        #[arg(long, default_value = "single_1")]
        saber: String,
        /// For `c`: the KOTOR clip before the combo (its first seconds), or
        /// several, comma-separated, each played whole
        #[arg(long, default_value = "pause1")]
        kotor_clip: String,
        /// Write the feet, hands and head positions over the JA part (CSV)
        #[arg(long)]
        trace: Option<std::path::PathBuf>,
        /// For a and c: `kotor` to hold K1 hilts (the style picks them), or
        /// `ja` for the JA sabers' own
        #[arg(long, default_value = "kotor")]
        hilt: String,
        /// For K1 hilts: the blade colour (blue, red, green, yellow,
        /// purple), comma-separated per hand for two sabers
        #[arg(long, default_value = "blue")]
        color: String,
        /// Reproduce the jolting reference quirks (QUIRKS.md): playback's
        /// (Q-0003, Q-0004, Q-0010, Q-0017, Q-0028), deaths unblended
        /// (Q-0009), the thrown saber's jump back (Q-0007) and the look's
        /// (Q-0012 to Q-0014)
        #[arg(long)]
        quirks: bool,
        #[command(flatten)]
        loose: loose_args::LooseArgs,
        /// Commands to run, e.g. 'anim 0.5; screenshot; quit'
        #[arg(long)]
        cmds: Option<String>,
        #[arg(long)]
        headless: bool,
    },
    /// The saber animations measured headless against Movie Duels' poses
    /// on JA's skeleton
    Anim {
        #[command(subcommand)]
        verb: AnimVerb,
    },
    /// Step the robe solver again on a record of play (KJK_LOOSE_RECORD),
    /// without the game, and count the boot vertices that come out through
    /// the back of the robe in each frame. The same record gives the same
    /// count every time, so it weighs a change to the solver
    LooseReplay {
        /// k1 or tsl
        game: String,
        /// The body model the record moved, e.g. pmbim
        body: String,
        /// The record, from KJK_LOOSE_RECORD=<file> kjk play …
        record: std::path::PathBuf,
        /// Write each frame's game time and count here (CSV)
        #[arg(long)]
        frames: Option<std::path::PathBuf>,
        /// Write each frame's robe as solved and as skinned, boots, solved
        /// points and capsules in the world here, one JSON line a frame, to
        /// plot them
        #[arg(long)]
        dump: Option<std::path::PathBuf>,
        /// Write every frame's skinned body into this folder, as the
        /// animation poses it and as the solver poses it, for an offline
        /// renderer or cloth solver
        #[arg(long)]
        export: Option<std::path::PathBuf>,
        /// Count the robe of this export of another build of the same
        /// record (its --export folder) the same way, frame by frame, to
        /// compare two builds on one body
        #[arg(long)]
        against: Option<std::path::PathBuf>,
    },
    /// Decode a texture (tpc, else tga) and write its first mip as PNG.
    Texture {
        /// k1 or tsl
        game: String,
        /// Texture resref, without extension
        resref: String,
        #[arg(long)]
        module: Option<String>,
        /// Output folder; defaults to kjk-artifacts/textures/<game>
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
    /// Write a module's rooms as `.glb` files (UV1, UV2, normals,
    /// `texture|lightmap` materials, mesh indices, walkmesh), to make a
    /// mod's `rooms/<room>.glb` replacements from. Opens no window.
    ExportRoom {
        /// Module, e.g. 301nar
        module: String,
        /// Room models; every room of the module when none
        rooms: Vec<String>,
        /// k1 or tsl
        #[arg(long, default_value = "tsl")]
        game: String,
        /// A `.glb` file (one room) or a folder
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
    /// Give the floors of a module's rooms that have no lightmap a new one,
    /// seen from above, so that `detail-bake` lights them: writes
    /// `rooms/<room>.glb` replacements into a mod folder. Opens no window.
    UnwrapFloors {
        /// Module, e.g. 402dxn
        module: String,
        /// The floors' textures, with commas between, e.g. dxn_grs6,dxn_dirt2
        #[arg(long, value_delimiter = ',')]
        textures: Vec<String>,
        /// The textures of meshes to lay out from the side each face looks
        /// to, such as crates and walls, with commas between
        #[arg(long, value_delimiter = ',')]
        sides: Vec<String>,
        /// k1 or tsl
        #[arg(long, default_value = "tsl")]
        game: String,
        /// The metres between two meshes' rectangles on a lightmap
        #[arg(long, default_value_t = 3.0)]
        gap: f32,
        /// The mod folder to write `rooms/` into
        #[arg(long)]
        out: std::path::PathBuf,
    },
    /// Write a part of each of a module's rooms, `rooms/<room>/<part>.glb`,
    /// into a mod folder: it hides meshes of the room and adds meshes in
    /// their place, which share a new lightmap `<room>_tr` that only a bake
    /// lights. Opens no window.
    RoomPart {
        /// Module, e.g. 401dxn
        module: String,
        /// The part's name, which is its file's name
        #[arg(long, default_value = "trunks")]
        part: String,
        /// A folder of `.glb` files, each standing in for the meshes of one
        /// node, named by its `asset.extras` `room` and `replaces`
        #[arg(long)]
        from: Option<std::path::PathBuf>,
        /// Nodes whose meshes are hidden with nothing in their place, as
        /// <room>:<node>, with commas between
        #[arg(long, value_delimiter = ',')]
        hide: Vec<String>,
        /// k1 or tsl
        #[arg(long, default_value = "tsl")]
        game: String,
        /// The metres between two files' rectangles on the lightmap
        #[arg(long, default_value_t = 0.5)]
        gap: f32,
        /// The mod folder to write `rooms/` into
        #[arg(long)]
        out: std::path::PathBuf,
    },
    /// Shape the rock walls of a module's area (the shape numbers of
    /// `surface/materials.toml`) and write the bake the game draws them
    /// from, `surface/shapes/<area>.bin`, into the mod folder of the rock
    /// file or `--out`. Give the mods with `--profile`. Opens no window.
    BakeWalls {
        /// Module, e.g. 402dxn
        module: String,
        /// k1 or tsl
        #[arg(long, default_value = "tsl")]
        game: String,
        /// The mod folder to write `surface/shapes/` into
        #[arg(long)]
        out: Option<std::path::PathBuf>,
        /// Write one file per room, in `surface/shapes/<area>/`. Without
        /// it, the bake is split per room only when one file would pass
        /// the mod packer's limit of 32 MiB.
        #[arg(long)]
        per_room: bool,
        /// Shape nothing, and write the meshes of this existing bake file
        /// again, unchanged, one file per room
        #[arg(long)]
        from: Option<std::path::PathBuf>,
    },
    /// Shape the floors a module's ground file takes over (its `[shape]`
    /// table) into a bake the game draws them from,
    /// `ground/<area>.shape.bin`, with the water its basins hold,
    /// `ground/<area>.water.png`, in the mod folder of the ground file or
    /// `--out`. Give the mods with `--profile`. Opens no window.
    BakeFloor {
        /// Module, e.g. 402dxn
        module: String,
        /// k1 or tsl
        #[arg(long, default_value = "tsl")]
        game: String,
        /// The mod folder to write `ground/` into
        #[arg(long)]
        out: Option<std::path::PathBuf>,
        /// Raise silt around pieces of this rule in the profile's existing
        /// floor bake. Write to a separate mod folder with --out.
        #[arg(long, requires = "out")]
        silt_rule: Option<String>,
        /// Extend the silt into gaps along the profile's baked rock walls.
        #[arg(long, requires = "silt_rule")]
        silt_walls: bool,
        /// Also write a copy of the rock bake with soil contact measured
        /// from the finished bank. Requires a separate output layer.
        #[arg(long, requires = "silt_walls")]
        silt_contact: bool,
    },
    /// Compute the 3D wall and trunk surface measures for hanging plants
    /// (`flora/<area>.hanging.toml`) and write the field cache
    /// (`flora/<area>.hanging.field.bin`) into the rules' mod folder or `--out`.
    /// Give the mods with `--profile`. Opens no window.
    BakeHanging {
        /// Module, e.g. 402dxn
        module: String,
        /// k1 or tsl
        #[arg(long, default_value = "tsl")]
        game: String,
        /// The mod folder to write `flora/` into
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
    /// Bake impostor kinds (`impostors/<kind>.toml`) into the pictures the
    /// tree background draws (`impostors/<kind>.color.png`, `.normal.png`
    /// and `.bake.toml`), next to each kind file or in `--out`. With
    /// `--kind`, that kind. Without it, every kind the module's background
    /// file (`background/<area>.toml`) names. Give the mods with
    /// `--profile`. Opens no window.
    BakeImpostors {
        /// Module, e.g. 402dxn
        module: String,
        /// The one kind to bake
        #[arg(long)]
        kind: Option<String>,
        /// k1 or tsl
        #[arg(long, default_value = "tsl")]
        game: String,
        /// The mod folder to write `impostors/` into
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
    /// Read the ships that a game's own sky flies over a module, and write
    /// them as `[[ship]]` and `[[lane]]` tables for its sky file
    /// (`docs/SKY.md`), each on its exact path. Opens no window.
    SkyShips {
        /// Module, e.g. tat_m18aa
        module: String,
        /// k1 or tsl
        #[arg(long, default_value = "k1")]
        game: String,
        /// Only these rooms, with commas between them
        #[arg(long, value_delimiter = ',')]
        rooms: Vec<String>,
        /// The file to write. Without it the tables are printed.
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
    /// The tools of the far view, everything a player sees but can never
    /// reach (`docs/DISTANCE.md`)
    Distance {
        #[command(subcommand)]
        verb: distance_cli::Verb,
    },
    /// List the seams of a module's rock walls, where one rock wall mesh
    /// ends against another, longest first, each with a camera that looks
    /// at it. Give the mods with `--profile`. Opens no window.
    RockSeams {
        /// Module, e.g. 402dxn
        module: String,
        /// k1 or tsl
        #[arg(long, default_value = "tsl")]
        game: String,
        /// Write the cameras to this file, one line "name x y z yaw pitch"
        #[arg(long)]
        cams: Option<std::path::PathBuf>,
        /// The most seams listed
        #[arg(long, default_value_t = 12)]
        most: usize,
        /// Only the seams within R metres of X Y Z: four numbers
        #[arg(long, num_args = 4, value_names = ["X", "Y", "Z", "R"], allow_negative_numbers = true)]
        near: Option<Vec<f32>>,
    },
    /// Measure the room between the edge of a module's walkable ground and
    /// the foot of its rock walls: how much of the edge runs how far from
    /// the rock. Give the mods with `--profile`. Opens no window.
    WallRoom {
        /// Module, e.g. 402dxn
        module: String,
        /// k1 or tsl
        #[arg(long, default_value = "tsl")]
        game: String,
    },
    /// Measure the tree meshes an area's bark takes (`surface_bark`): their
    /// corners, triangles, lightmaps, height, the metres one unit of their
    /// texture coordinates covers, and their hard edges. Give the mods with
    /// `--profile`. Opens no window.
    BarkTrunks {
        /// Module, e.g. 401dxn
        module: String,
        /// k1 or tsl
        #[arg(long, default_value = "tsl")]
        game: String,
    },
    /// Write placeable and door models as `.glb` files, to make a mod's
    /// `models/<model>.glb` replacements from. Opens no window.
    ExportModel {
        /// Model names, e.g. dor_nar01 plc_metalbox
        models: Vec<String>,
        /// The module whose files are searched too, e.g. 301nar
        #[arg(long)]
        module: Option<String>,
        /// k1 or tsl
        #[arg(long, default_value = "tsl")]
        game: String,
        /// A `.glb` file (one model) or a folder
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
    /// List or run Golden KOTOR Scenarios (`data/golden/*.toml`).
    Golden {
        #[command(subcommand)]
        verb: GoldenVerb,
    },
    /// Play: a KOTOR character on a stage, moving as a JA player,
    /// with JA's third-person camera. Mouse to look, WASD to move, space to
    /// jump, C to crouch (while running: roll), Shift to walk, E to
    /// use (open a door), the left button to attack, the right one for the
    /// weapon's other mode (a blaster's feat special), ] and [ to pick the
    /// hand, L to cycle the saber style, 1 to 9 and 0 to use the ten slots of the
    /// action bar, F held to open the power wheel, H to holster the weapon,
    /// B to switch weapon sets, V for TSL's next Form. The power wheel uses
    /// the entry the mouse points at when F is let go. The grenades' slot or
    /// wheel entry readies a grenade. The left button then charges and
    /// throws it, and the right button puts it away. A door or trigger
    /// that leads out loads its module. The module's creatures move and
    /// fight as the sim has them.
    Play(Box<cli_play::PlayArgs>),
    /// Host a session others join over UDP: `kjk play` for more seats,
    /// listening on a port (`KJK_NETEM` or `--netem` shape what it sends).
    Host(Box<cli_host::HostArgs>),
    /// Join a host's session (`kjk host`) at `host[:port]`: its stage is
    /// loaded here, and this player takes a free seat.
    Join(cli_join::JoinArgs),
    /// The first-run setup: the three games found or chosen, then KOTOR's
    /// shared data imported (a plain `kjk` opens on it until it is done)
    Setup {
        /// Start the import at once when every game is found
        #[arg(long)]
        start: bool,
    },
    /// Imports an install's shared data into the store once (docs/IMPORT.md):
    /// every item and creature template and every voiced line's length;
    /// plans then take them
    Import {
        /// k1 or tsl
        game: String,
        /// Make every product again, even those already there
        #[arg(long)]
        force: bool,
        /// The module planned with and without the products, to compare
        #[arg(long, default_value = "end_m01aa")]
        module: String,
    },
    /// The games' movies: kjk's Bink decoder checked against ffmpeg, and
    /// movies made by ffmpeg into the store
    Movie {
        #[command(subcommand)]
        verb: MovieVerb,
    },
    /// The new lighting as a download (`kjk_game::lighting_bakes`): a
    /// game's baked lightmaps checked against its files, installed into the
    /// store, listed and removed. The launcher downloads the files.
    Lighting {
        #[command(subcommand)]
        verb: LightingVerb,
    },
    /// The store every worktree shares (docs/IMPORT.md): imported game data
    /// and other derived files
    Store {
        #[command(subcommand)]
        verb: StoreVerb,
    },
    /// A player's bug report (docs/BUG-REPORTS.md): what it says, and its
    /// flight recording replayed
    Report {
        #[command(subcommand)]
        verb: ReportVerb,
    },
    /// Co-op session diagnostics
    Coop {
        #[command(subcommand)]
        verb: CoopVerb,
    },
    /// A module played headless goal by goal: walking to what a goal
    /// names, using it, answering, fighting, on into the next module; a
    /// goal not met in time is a blocker (`playthrough.rs`)
    #[cfg(feature = "checks")]
    Playthrough {
        /// k1 or tsl
        game: String,
        module: String,
        /// The goals, `;` or new lines between them, or a file of them
        route: String,
        /// Arrive at this door or waypoint (by tag)
        #[arg(long)]
        arrive: Option<String>,
        /// The player's sheet, as `kjk play --class`
        #[arg(long, default_value = "soldier")]
        class: String,
        /// A script global set before the first step, NAME=NUMBER;
        /// repeatable
        #[arg(long = "global", value_parser = by_hand::parse_global)]
        globals: Vec<(String, i32)>,
        /// A script of the first module run for the player at the end of
        /// the first step, as `kjk play --run`; repeatable
        #[arg(long = "run")]
        scripts: Vec<String>,
        /// The first module's creatures with this tag in the party, as
        /// `kjk play --follow`; repeatable
        #[arg(long = "follow")]
        followers: Vec<String>,
        /// How long each goal may take (seconds of play)
        #[arg(long, default_value_t = 90)]
        goal_seconds: u64,
        /// The player never drops below 1 HP (the sheet's immortal flag): a
        /// walk that tests what the scripts do, not the fights' balance
        #[arg(long)]
        god: bool,
        /// The player's blows count ten times over, in KOTOR 2 each with the
        /// greatest chance to hit: a playtest's fights end quickly (a test
        /// aid, as `--god`)
        #[arg(long)]
        mighty: bool,
        /// The player's blows count once, though the checkpoint was made
        /// with `--mighty`: a run that measures the fights (`facts.json`'s
        /// `fights`, each beside KOTOR's forecast for it)
        #[arg(long, conflicts_with = "mighty")]
        fair: bool,
        /// From a checkpoint: the player's character made again by
        /// `--build`'s creation, wearing the build's `wear` items for its
        /// level, and its levels taken again by the build's plan before
        /// the first goal (the balance bench's reference character; the
        /// story's state is the checkpoint's)
        #[arg(long, requires = "build")]
        remake: bool,
        /// Starts from a checkpoint made with other level data than this
        /// build's (a dev aid while the chain is remade: the checkpoint's
        /// module takes this build's data, the other modules it left are
        /// met anew; not the run the chain would have made)
        #[arg(long)]
        stale: bool,
        /// Every conversation line heard out (by default the player clicks
        /// past each, as a player skips dialogue)
        #[arg(long)]
        listen: bool,
        /// This conversation's lines heard out, the others clicked past
        /// (a route's own bot presses on through a long `--listen`);
        /// repeatable
        #[arg(long = "listen-to")]
        listen_to: Vec<String>,
        /// The player's rank in a skill, NAME=RANK, as `kjk play --skill`;
        /// repeatable
        #[arg(long = "skill", value_parser = by_hand::parse_skill)]
        skills: Vec<(usize, u8)>,
        #[command(flatten)]
        blocks: Blocks,
        /// The folder the route's `save` goals write their checkpoints to
        /// (default kjk-artifacts/checkpoints/GAME)
        #[arg(long)]
        save_to: Option<std::path::PathBuf>,
        /// `chaos`: two phantom guests fly remote droids at random, every
        /// button of their kit pressed; the story kept as a plain run's
        #[arg(long, value_parser = ["chaos"])]
        droids: Option<String>,
        /// A build file (`playthrough::build`): the character a new game
        /// makes through character creation, and the plan its level-ups
        /// follow
        #[arg(long)]
        build: Option<std::path::PathBuf>,
        /// Play the route in a 2-seat co-op session over simulated network
        /// conditions (`playthrough::coop`), Seat 0 and Seat 1 taking turns
        #[arg(long, conflicts_with = "droids")]
        coop: bool,
        /// Network conditions between host and guest under `--coop`
        #[arg(long, default_value = crate::playthrough::coop::DEFAULT_NETEM)]
        coop_netem: String,
        /// Play with the built-in Classic KOTOR combat mode. The player's
        /// party fights every other fight in classic real time with pause
        /// and the rest in the action combat, and a few fights switch mode
        /// halfway through
        /// (`playthrough::hybrid`). Checkpoints are kept under
        /// `kjk-artifacts/checkpoints/<game>-hybrid/`
        #[arg(long, conflicts_with_all = ["droids", "coop"])]
        hybrid: bool,
        /// Play with this mod folder on top of the clean install. It can be given more than
        /// once, and the last one is the highest. The run folder then also gets
        /// `mod_events.txt` with every event that mods can hear, and `facts.json` says what the
        /// code of each mod cost
        #[arg(long = "mod", value_name = "FOLDER")]
        mods: Vec<std::path::PathBuf>,
    },
    /// A game's routes (`data/routes/<game>/`) played through as the chain
    /// they make, each from the checkpoint its header names, the branches
    /// beside the main way (`chain.rs`); logs, checkpoints and facts.json in
    /// one run folder, the checkpoints of each route met kept for the next
    /// run, an identical route's rerun taken from the cache
    #[cfg(feature = "checks")]
    Chain {
        /// k1 or tsl
        game: String,
        /// Routes by file name, each with every route after it; none, all
        routes: Vec<String>,
        /// The routes named (none: all) each alone, from the checkpoint kept
        /// for it (the last met run of the route before it saved it), all at
        /// once as the jobs allow; `--quick` with none named: every route
        /// so, a signal in minutes (the serial chain stays the merge gate)
        #[arg(long, visible_alias = "quick")]
        alone: bool,
        /// Playthroughs at once (default: half the cores)
        #[arg(long)]
        jobs: Option<usize>,
        #[command(flatten)]
        blocks: Blocks,
        /// How long each goal may take (default: the playthrough's)
        #[arg(long)]
        goal_seconds: Option<u64>,
        /// Every route with `--mighty`, beside its header's flags
        #[arg(long)]
        mighty: bool,
        /// Every route with this skill rank, NAME=RANK, as `playthrough
        /// --skill`; repeatable
        #[arg(long = "skill")]
        skills: Vec<String>,
        /// Without the game's chain flags (`data/routes/GAME/chain.flags`,
        /// k1's `--mighty --skill security=2`): each route with its
        /// header's flags and those given here only
        #[arg(long)]
        bare: bool,
        /// Every route played, none taken from the cache of identical runs
        /// (same binary, game data, start checkpoint, route and flags)
        #[arg(long)]
        no_cache: bool,
        /// Each route's command and whether the cache has its outcome;
        /// nothing played
        #[arg(long)]
        dry_run: bool,
        /// The checkpoints `data/routes/GAME/saves.list` names written as
        /// saves (k1-01, k1-02, ...) from a worktree too; the main checkout
        /// always writes them
        #[arg(long)]
        saves: bool,
        /// `chaos`: every route alone, from the plain chain's checkpoint,
        /// with two chaos droids; its story changes at every module left,
        /// against the last plain chain's, listed for review
        #[arg(long, value_parser = ["chaos"])]
        droids: Option<String>,
        /// Play every route in a 2-seat co-op session (`--coop-netem`),
        /// keeping checkpoints under `kjk-artifacts/checkpoints/<game>-coop/`
        #[arg(long, conflicts_with = "droids")]
        coop: bool,
        /// Network conditions between host and guest under `--coop`
        #[arg(long, default_value = crate::playthrough::coop::DEFAULT_NETEM)]
        coop_netem: String,
        /// Every route played with `--hybrid`: the Classic KOTOR combat mod
        /// loaded, and the party's fights alternating between classic
        /// real time with pause and the action combat. Checkpoints are kept
        /// under `kjk-artifacts/checkpoints/<game>-hybrid/`
        #[arg(long, conflicts_with_all = ["droids", "coop"])]
        hybrid: bool,
    },
    /// The saves of past releases each release is checked against
    /// (docs/RELEASE.md): captured into a corpus, then loaded on this build
    #[cfg(feature = "probes")]
    Saves {
        #[command(subcommand)]
        verb: SavesVerb,
    },
    #[cfg(feature = "probes")]
    #[command(flatten)]
    Verb(verbs::Verb),
    /// An area's lightmaps made four times larger, with the detail the
    /// stored size cannot hold. The level editor's Bake buttons run it.
    #[cfg(all(feature = "editor_tools", not(feature = "probes")))]
    DetailBake(editor_tools::DetailBakeArgs),
    /// A module's collision: the containment audit, which the level
    /// editor's Audit button runs.
    #[cfg(all(feature = "editor_tools", not(feature = "probes")))]
    Collision {
        #[command(subcommand)]
        verb: editor_tools::CollisionTools,
    },
    /// Run one compiled script once in a module installed headless for an
    /// object or the player, then step on: the trace of what it and the
    /// scripts it started called, the conversation lines, and faults
    #[cfg(feature = "editor_tools")]
    TryScript {
        /// k1 or tsl
        game: String,
        /// The module, e.g. ebo_m12aa
        module: String,
        /// The script's resref, e.g. kje_hello
        script: String,
        /// The tag of the object it runs for (OBJECT_SELF); the player
        /// when left out
        #[arg(long)]
        on: Option<String>,
        /// How long to step on after it runs, for what it delays
        #[arg(long, default_value_t = 2.0)]
        seconds: f32,
        /// The script's debug notes (NAME.ndb, beside its .ncs): the run
        /// is also printed line by line, with its locals and globals
        #[arg(long)]
        debug: Option<String>,
        /// Print the whole trace: what the module's other scripts called
        /// while the world was stepped, too
        #[arg(long)]
        all: bool,
    },
    /// Play one conversation headless: the player talks to the object
    /// tagged --on, answers each offer by --picks, and the transcript is
    /// printed
    #[cfg(feature = "editor_tools")]
    TryConversation {
        /// k1 or tsl
        game: String,
        /// The module, e.g. ebo_m12aa
        module: String,
        /// The conversation's resref, e.g. kje_talk
        dialog: String,
        /// The tag of the object the player talks to: the conversation's
        /// owner
        #[arg(long)]
        on: String,
        /// The replies to take, by their place among those offered (from
        /// 1), in order, e.g. 2,1; the first when the list runs out
        #[arg(long, value_delimiter = ',')]
        picks: Vec<u8>,
        /// How long to step on, seconds
        #[arg(long, default_value_t = 30)]
        seconds: u64,
    },
    /// Copy one resource out of the install, after precedence.
    Extract {
        /// k1, tsl or ja
        game: String,
        /// `resref.ext`, e.g. appearance.2da
        resource: String,
        #[arg(long)]
        module: Option<String>,
        /// Output folder; defaults to kjk-artifacts/extract/<game>
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
}

/// Where a run stops: at its first blocked goal, by default (each goal
/// after it would spend `--goal-seconds`, and in a chain no route starts
/// after it), or not.
#[cfg(feature = "checks")]
#[derive(clap::Args)]
pub(crate) struct Blocks {
    /// Play on past a blocked goal: every goal after it tried, and in a
    /// chain every route whose checkpoint was saved (by default a run stops
    /// at its first block)
    #[arg(long, overrides_with = "fail_fast")]
    keep_going: bool,
    /// The default (kept so older command lines run); undoes an earlier
    /// `--keep-going`
    #[arg(long, hide = true, overrides_with = "keep_going")]
    fail_fast: bool,
}

#[cfg(feature = "checks")]
impl Blocks {
    pub(crate) fn fail_fast(&self) -> bool {
        self.fail_fast || !self.keep_going
    }
}

#[derive(Subcommand)]
enum AnimVerb {
    /// Plays every saber case (each Movie Duels stance, weapon and body,
    /// under MDA and JA's rules) in the arena and writes each state's worst
    /// values to `cases.json` and `report.md`
    Audit(anim_audit::cases::AuditArgs),
}

#[derive(Subcommand)]
enum MovieVerb {
    /// The movie container's checks, on frames made here
    Check,
    /// kjk's Bink decoder compared with ffmpeg on the install's movies
    /// (every one by default): each picture must match exactly
    Compare {
        /// k1 or tsl
        game: String,
        /// The movies, e.g. 01a legal; all of them when left out
        names: Vec<String>,
        /// Compare only each movie's first frames
        #[arg(long)]
        frames: Option<usize>,
    },
    /// Make movies ours now (every one by default), kept in the store
    Import {
        /// k1 or tsl
        game: String,
        /// The movies, e.g. 01a legal; all of them when left out
        names: Vec<String>,
    },
}

#[derive(Subcommand)]
enum GoldenVerb {
    /// List all Golden KOTOR Scenarios under data/golden/
    List,
    /// Run Golden KOTOR Scenarios against installed games
    Run {
        /// k1, tsl, or all
        #[arg(default_value = "all")]
        game: String,
        /// Comma-separated scenario name filter
        #[arg(long)]
        only: Option<String>,
        /// Keep child run folders after passing
        #[arg(long)]
        keep: bool,
        /// Print JSON report to stdout
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum CoopVerb {
    /// Prints the simulation digests co-op compares for one module so two
    /// machines can compare their built worlds without joining
    Digests {
        /// Module name, such as end_m01aa or 001ebo
        #[arg(long)]
        module: String,
        /// k1 or tsl
        #[arg(long, default_value = "k1")]
        game: String,
        /// Optional arrival door or waypoint tag
        #[arg(long)]
        arrival: Option<String>,
        /// Number of co-op players the module is planned for
        #[arg(long, default_value_t = 1)]
        players: u8,
        /// Build without Jedi Academy animations (KOTOR-only stand-in mode)
        #[arg(long)]
        no_ja: bool,
        /// Print JSON to stdout
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum ReportVerb {
    /// The build, machine, note, breadcrumbs, crash, log's end, what the
    /// flight segments span, and whether its data is this install's
    Show { zip: std::path::PathBuf },
    /// Replays the last flight segment headless and says whether it
    /// matched
    Replay {
        zip: std::path::PathBuf,
        /// Stop at the last checkpoint at or before this tick
        #[arg(long)]
        to_tick: Option<u64>,
        /// Only check it; without, it also says how to watch it
        #[arg(long)]
        headless: bool,
        /// Replay even when this install's data is not the player's
        /// (another edition or a mod), up to where it diverges
        #[arg(long)]
        ignore_data: bool,
    },
    /// Starts the original KOTOR 1 or KOTOR 2 as the report was made, as `kjk
    /// original` does. The module and the conversation come from the
    /// report. The player's spot, the globals, the party, the gold and the
    /// XP come from its save, when this build reads it. Options given win
    /// over the report's. The matching `kjk original` command is printed
    #[cfg(feature = "probes")]
    Original {
        zip: std::path::PathBuf,
        #[command(flatten)]
        start: Box<cli_play::Start>,
        #[command(flatten)]
        run: verbs::OriginalRun,
    },
}

#[cfg(feature = "probes")]
#[derive(Subcommand)]
enum SavesVerb {
    /// Copies saves into the corpus (`kjk-artifacts/save-corpus/<tag>/`), a
    /// story made for those without one
    Capture {
        /// The release the saves are of: v0.5.0, or main-646e008 for a
        /// commit of main
        tag: String,
        /// k1 or tsl
        #[arg(long, default_value = "k1")]
        game: String,
        /// Slot folders, zips of one, or chain checkpoints (`.kjkv`); without
        /// them the game's Endar Spire, Taris, Korriban (K1) or Peragus
        /// (TSL) checkpoints in `kjk-artifacts/checkpoints/<game>/`
        #[arg(long, num_args = 1..)]
        from: Vec<std::path::PathBuf>,
    },
    /// Loads every save of the corpus on this build: migrated, re-stamped,
    /// reconciled, 300 ticks, a module left entered again, its story
    /// restored; a table, and a failure if any save failed
    Check {
        /// The corpus's folder; `kjk-artifacts/save-corpus` without it
        corpus: Option<std::path::PathBuf>,
    },
}

#[derive(Subcommand)]
enum LightingVerb {
    /// Compare a lighting download's manifest with this game's files, and
    /// say whether it may be installed
    Check {
        /// The manifest, `kjk-lighting-<game>-<label>.txt`
        manifest: std::path::PathBuf,
        /// k1 or tsl: refuse a manifest for the other game
        #[arg(long)]
        game: Option<String>,
        /// Print JSON objects, one a line, the answer last
        #[arg(long)]
        json: bool,
    },
    /// Check, then install a lighting download into the store, in place of
    /// an earlier one of its game
    Install {
        /// The manifest, `kjk-lighting-<game>-<label>.txt`
        manifest: std::path::PathBuf,
        /// The zip the manifest names
        zip: std::path::PathBuf,
        /// Print JSON objects, one a line, the answer last
        #[arg(long)]
        json: bool,
    },
    /// Add the exact lines of a second manifest to the installed lighting
    /// download of the same zip, without the zip
    Refresh {
        /// The second manifest, `kjk-lighting-<game>-<label>.manifest-2.txt`
        manifest: std::path::PathBuf,
        /// Print one JSON object on one line
        #[arg(long)]
        json: bool,
    },
    /// What lighting download is installed for each game
    Status {
        /// Print one JSON object on one line
        #[arg(long)]
        json: bool,
    },
    /// Remove a game's lighting download
    Remove {
        /// k1 or tsl
        game: String,
        /// Print one JSON object on one line
        #[arg(long)]
        json: bool,
    },
    /// Pack a game's finished bakes into a lighting download: a zip and its
    /// manifest (`lighting_pack`)
    #[cfg(feature = "probes")]
    Pack {
        /// k1 or tsl
        game: String,
        /// The folder of the game's bakes, one folder for each module
        folder: std::path::PathBuf,
        /// The folder to write the zip and the manifest into
        #[arg(long)]
        out: std::path::PathBuf,
        /// The download's label, in its file names
        #[arg(long, default_value = "1")]
        label: String,
        /// Only the sets under a folder of this name, e.g. the round c1
        #[arg(long)]
        round: Option<String>,
    },
    /// How bright each baked lightmap of an area is on screen, against the
    /// game's own stored lightmap of the same name (`lighting_sweep`)
    #[cfg(feature = "probes")]
    Sweep {
        /// k1 or tsl
        game: String,
        /// The area's module, which holds its stored lightmaps
        module: String,
        /// The area's folder of baked lightmaps
        set: std::path::PathBuf,
    },
    /// Write the second manifest of a lighting download packed before the
    /// exact lines, stamped over this machine's files (`lighting_pack`)
    #[cfg(feature = "probes")]
    Restamp {
        /// The download's manifest, `kjk-lighting-<game>-<label>.txt`
        manifest: std::path::PathBuf,
        /// The zip the manifest names
        zip: std::path::PathBuf,
        /// The second manifest to write
        #[arg(long)]
        out: std::path::PathBuf,
    },
}

#[derive(Subcommand)]
enum StoreVerb {
    /// Where it is (KJK_STORE, else the user's cache folder)
    Path,
    /// What each kind of file takes
    Du,
    /// Removes what no run used for a while
    Gc {
        #[arg(long, default_value_t = 30)]
        days: u64,
        /// Only count what would go
        #[arg(long)]
        dry_run: bool,
    },
    /// Its rules checked on a scratch root
    Check,
}

/// The command line, parsed on a thread of its own. Unoptimised, clap's
/// derive builds each subcommand tree in one frame, and they nest: `Command`
/// (~450 KB) holds `Verb` (~500 KB), which holds `ScriptVerb` (~450 KB).
/// That overflows Windows' 1 MB main thread before anything prints; macOS and
/// Linux give the main thread 8 MB. Release frames are a fraction of that.
fn parse_cli() -> Cli {
    on_cli_thread(|| {
        use clap::{CommandFactory, FromArgMatches};
        // The program's stamp (`run`), which `--version` prints.
        let stamp = kjk_game::build_stamp();
        let version: &'static str =
            Box::leak(format!("{} ({})", stamp.version, stamp.git_sha).into_boxed_str());
        let matches = Cli::command().version(version).get_matches();
        Cli::from_arg_matches(&matches).unwrap_or_else(|error| error.exit())
    })
}

/// `parse`, run on a thread with the stack that clap's command tree needs
/// (`parse_cli`).
fn on_cli_thread<T: Send + 'static>(parse: impl FnOnce() -> T + Send + 'static) -> T {
    const STACK: usize = 8 << 20;
    std::thread::Builder::new()
        .name("cli".into())
        .stack_size(STACK)
        .spawn(parse)
        .expect("the command line's thread starts")
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// Where one walk of `kjk collision walk` starts and ends: the feet, in
/// metres.
#[cfg(feature = "probes")]
pub type WalkPoints = ([f32; 3], [f32; 3]);

/// What a command line asks for by name or by point (`asked`).
#[cfg(feature = "probes")]
#[derive(Debug, PartialEq)]
pub enum Asked {
    /// The compiled script that `try-script` runs or that `script
    /// decompile` reads.
    Compiled(String),
    /// The script source that `script compile` compiles.
    Source(String),
    /// The conversation that `try-conversation` plays.
    Conversation(String),
    /// The one walk of `collision walk`, from one point to another, or
    /// `None` for drawn walks.
    Walk(Option<WalkPoints>),
    /// Any other command.
    Other,
}

/// A command line, without the program's name, parsed as `kjk` parses its
/// own (`parse_cli`). Gives what its command asks for, worked out by the
/// same functions the command itself uses. A line that clap refuses is an
/// error with clap's words, and so is a walk's point that is not three
/// numbers. For the approved tests, as `cli_mod::parse_mod_args` is.
#[cfg(feature = "probes")]
pub fn asked(args: &[&str]) -> Result<Asked, String> {
    let line: Vec<String> = std::iter::once("kjk")
        .chain(args.iter().copied())
        .map(String::from)
        .collect();
    let cli =
        on_cli_thread(move || Cli::try_parse_from(line)).map_err(|error| error.to_string())?;
    match cli.command {
        Some(Command::TryScript { script, .. }) => {
            Ok(Asked::Compiled(script_try::script_name(&script)))
        }
        Some(Command::TryConversation { dialog, .. }) => {
            Ok(Asked::Conversation(talk_run::dialog_name(&dialog)))
        }
        Some(Command::Verb(verb)) => verbs::verb_asked(verb),
        _ => Ok(Asked::Other),
    }
}

/// Parses a `kjk` command line (without the program name) and returns the
/// parsed global `--profile` path, for tests verifying that `--profile` reaches
/// every command.
pub fn parse_global_profile(args: &[&str]) -> Result<Option<std::path::PathBuf>, String> {
    let line: Vec<String> = std::iter::once("kjk")
        .chain(args.iter().copied())
        .map(String::from)
        .collect();
    let cli =
        on_cli_thread(move || Cli::try_parse_from(line)).map_err(|error| error.to_string())?;
    Ok(cli.profile)
}

/// Parses a `kjk` command line (without the program name) and returns the
/// parsed global `--bake` path.
pub fn parse_global_bake(args: &[&str]) -> Result<Option<std::path::PathBuf>, String> {
    let line: Vec<String> = std::iter::once("kjk")
        .chain(args.iter().copied())
        .map(String::from)
        .collect();
    let cli =
        on_cli_thread(move || Cli::try_parse_from(line)).map_err(|error| error.to_string())?;
    Ok(cli.bake)
}

/// Every command of the program with its arguments, for tests that must not
/// forget a new command.
pub fn commands() -> clap::Command {
    on_cli_thread(<Cli as clap::CommandFactory>::command)
}

/// Parses and dispatches a `kjk` command line through the same command match as
/// [`run`], for tests verifying that
/// `--profile` reaches every command handler in `lib.rs` and `verbs.rs`. It
/// runs with no rendering system and no commit stamp, so
/// `kjk_game::build_stamp` gives `dev` and `unknown`.
pub fn dispatch_cli_for_test(args: &[&str]) -> Result<ExitCode, String> {
    set_engine();
    game_render::runtime::install(&[]);
    let line: Vec<String> = std::iter::once("kjk")
        .chain(args.iter().copied())
        .map(String::from)
        .collect();
    let cli =
        on_cli_thread(move || Cli::try_parse_from(line)).map_err(|error| error.to_string())?;
    let size = cli.size.unwrap_or(scene::HEADLESS_SIZE);
    Ok(dispatch(cli, size))
}

/// Invokes every profile-aware command handler with `discovery` and `profile`
/// directly, returning each handler's `Result` so tests can verify that
/// `LoadedProfile` actually reaches `open_with_profile` / `LevelData` in every
/// path (`module`, `collision audit`, `detail-bake`, `try-script`,
/// `try-conversation`, and `sim`). `play` is not one of them, because it
/// pauses a mod that needs Jedi Academy instead of failing.
#[cfg(feature = "probes")]
pub fn verify_profile_handlers(
    discovery: &vfs::Discovery,
    profile: &std::sync::Arc<kjk_game::profile::LoadedProfile>,
) -> Vec<(&'static str, Result<(), String>)> {
    set_engine();
    game_render::runtime::install(&[]);
    let module_res =
        viewer::load_module_with(discovery, "tsl", "001ebo", Some(profile.as_ref()), None)
            .map(|_| ());
    let collision_res = collision_verbs::load_with_profile(
        discovery,
        "tsl",
        "001ebo",
        collision_verbs::ClipChoice::BuiltIn,
        Some(profile.as_ref()),
    )
    .map(|_| ());
    let detail_bake_res =
        detail_bake::install_with(discovery, "001ebo", Some("tsl"), Some(profile.as_ref()))
            .map(|_| ());
    let script_res = script_try::tried(
        discovery,
        ("tsl", "001ebo", "k_test"),
        (None, 1.0),
        (None, false),
        Some(profile.as_ref()),
    )
    .map(|_| ());
    let talk_res = talk_run::try_conversation_lines(
        discovery,
        "tsl",
        "001ebo",
        ("dlg", "npc"),
        Vec::new(),
        1,
        Some(profile.as_ref()),
    )
    .map(|_| ());
    let sim_res = levels::Installers::with_profile(Some(std::sync::Arc::clone(profile)))
        .get(discovery, "tsl")
        .map(|_| ());
    vec![
        ("viewer::load_module_with", module_res),
        ("collision_verbs::load_with_profile", collision_res),
        ("detail_bake::install_with", detail_bake_res),
        ("script_try::tried", script_res),
        ("talk_run::try_conversation_lines", talk_res),
        ("sim_verbs::Installers::with_profile", sim_res),
    ]
}

/// A `--cmds` script read as `kjk play` reads it before the run starts: its
/// commands parsed (`console::parse`), and every line for the console's
/// table checked against the table (`commands_verb::check_script`). A run
/// of `kjk` has nothing that reads edit requests, so an `edit` line is
/// refused here.
pub fn cmds_script(script: &str) -> Result<Vec<console::Command>, String> {
    let commands = console::parse(script).map_err(|error| error.to_string())?;
    commands_verb::check_script(&commands)?;
    Ok(commands)
}

/// What winit and gilrs read from the environment, set for Linux before
/// they start (and before any thread):
/// - The screen's scale, 1: X11 guesses it from the panel's size where
///   nothing sets it (2.2 on a Steam Deck), and the screens scale with the
///   window's height themselves (`ui::draw::scale`). A player's own
///   `WINIT_X11_SCALE_FACTOR` stands.
/// - Valve's pads (the Deck's own controls) mapped as this kernel lists
///   their buttons (`pad::linux`), after Steam's own mappings.
#[cfg(target_os = "linux")]
fn linux_environment() {
    const SCALE: &str = "WINIT_X11_SCALE_FACTOR";
    const MAPPINGS: &str = "SDL_GAMECONTROLLERCONFIG";
    if std::env::var_os(SCALE).is_none() {
        // SAFETY: set before any thread is started.
        unsafe { std::env::set_var(SCALE, "1") };
    }
    if let Some(ours) = kjk_game::pad::linux::valve_mappings() {
        let steams = std::env::var(MAPPINGS).unwrap_or_else(|_| String::new());
        // SAFETY: as above.
        unsafe { std::env::set_var(MAPPINGS, format!("{steams}\n{ours}")) };
    }
}

/// The commit and the release a program was built from, which the program
/// hands to `run` (`crates/launcher/build.rs`).
pub use kjk_game::BuildStamp;

/// Which views of the vehicles of kjk a program has. Each of them is a plugin of its own, so a
/// project can leave one out and put its own in its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VehicleViews {
    /// The vehicles, the ships, their shots and their effects
    /// (`game_vehicles::VehicleDrawingPlugin`).
    pub drawing: bool,
    /// The lines and marks on the screen (`game_vehicles::VehicleHudPlugin`).
    pub hud: bool,
    /// The cameras of the seats (`kjk_game::hud_api::VehicleCameraPlugin`).
    pub cameras: bool,
}

impl Default for VehicleViews {
    fn default() -> Self {
        Self {
            drawing: true,
            hud: true,
            cameras: true,
        }
    }
}

/// What a program is made of that uses this library
/// (`docs/modding-sdk/native/README.md`).
pub struct Program {
    pub stamp: BuildStamp,
    /// The rendering systems in crates of their own (`kjk_game::systems`).
    pub systems: &'static [kjk_game::systems::SystemCrate],
    /// The crates of a project that take part in the simulation. They come after those of kjk.
    pub parts: &'static [sim::Register],
    pub vehicle_views: VehicleViews,
}

/// Parses the command line and runs what it asks for, with the program's
/// commit stamp and the rendering systems in crates of their own that the
/// program `kjk` hands in (`kjk_game::systems`). The program stamps itself,
/// because only its build sees every crate it is built from, the rendering
/// systems among them.
pub fn run(stamp: BuildStamp, systems: &'static [kjk_game::systems::SystemCrate]) -> ExitCode {
    run_program(Program {
        stamp,
        systems,
        parts: &[],
        vehicle_views: VehicleViews::default(),
    })
}

/// The same for the program of a project, which can have more than `kjk`.
pub fn run_program(program: Program) -> ExitCode {
    #[cfg(feature = "probes")]
    vehicle_probes::begin();
    kjk_game::set_build_stamp(program.stamp);
    game_render::runtime::install(program.systems);
    match engine_with(program.parts) {
        // This is the first call, so nobody has asked for the engine yet.
        Ok(engine) => drop(ENGINE.set(engine)),
        Err(why) => {
            eprintln!("this program cannot start: {why}");
            return ExitCode::from(2);
        }
    }
    let _ = VEHICLE_VIEWS.set(program.vehicle_views);
    set_engine();
    launch_times::start();
    sim::combat::choose::log_choices(
        std::env::var_os("KJK_CHOICE_LOG").is_some_and(|value| value == "1"),
    );
    let mut cli = parse_cli();
    // A test switch: `KJK_PROFILE` names the profile when `--profile` does
    // not, so the perf server's runs can load the test bed's mod folders.
    if cli.profile.is_none() {
        cli.profile = std::env::var_os("KJK_PROFILE")
            .filter(|path| !path.is_empty())
            .map(std::path::PathBuf::from);
    }
    let size = cli.size.unwrap_or(scene::HEADLESS_SIZE);
    if cli.playtest_links {
        lifecycle::open_playtest_links();
    }
    kjk_game::settings::fix_session_collision();
    if cli.mute {
        // An environment variable, so the processes this one starts (a
        // restart into the menu, a sweep's children) are silent too.
        // SAFETY: set before any thread is started.
        unsafe { std::env::set_var(kjk_game::sound::MUTE, "1") };
    }
    if cli.no_splash {
        // SAFETY: set before any thread is started.
        unsafe { std::env::set_var(kjk_game::splash::NO_SPLASH, "1") };
    }
    if cli.no_ja {
        // An environment variable, so child processes (restarts, sweeps) run
        // without Jedi Academy too.
        // SAFETY: set before any thread is started.
        unsafe { std::env::set_var(kjk_game::NO_JA_VAR, "1") };
    }
    if let Some(lighting) = &cli.lighting {
        // An environment variable, so a restart into the menu keeps it.
        // SAFETY: set before any thread is started.
        unsafe { std::env::set_var(kjk_game::rolloff::LIGHTING_VAR, lighting) };
    }
    #[cfg(target_os = "linux")]
    linux_environment();
    if cli.reset_display {
        kjk_game::display::reset();
    }
    // The runs that play (a module, the menu, a session) read the installs:
    // opened on threads now, they are read while the rest starts.
    if matches!(
        cli.command,
        None | Some(
            Command::Module { .. } | Command::Play(_) | Command::Host(_) | Command::Join(_)
        )
    ) {
        installs::warm(&discover());
    }
    if let Some(game) = cli.game {
        kjk_game::screens::choose(game);
    }
    if cli.back_to_menu {
        session_flow::came_back();
    }
    if let Some(notice) = cli.notice.take() {
        session_flow::notice_at_start(notice);
    }
    child_run::end_when_late();
    let code = dispatch(cli, size);
    // N1: Cleanly stop any initialized StreamLoader and flush pending async
    // area-v7 bakes before process exit so short CLI runs keep their bakes.
    kjk_game::stream_loader::StreamLoader::shutdown_global_if_initialized();
    session::flush_pending_bakes(std::time::Duration::from_millis(500));
    code
}

/// Goes on as the program with the arguments `args` and the profile
/// `profile`. The arguments must not be options that `run` turns into
/// variables, such as `--mute`, because other threads run already.
fn run_line(profile: &std::path::Path, args: Vec<String>) -> ExitCode {
    let line = [std::ffi::OsString::from("kjk"), "--profile".into()]
        .into_iter()
        .chain([profile.as_os_str().to_owned()])
        .chain(args.into_iter().map(Into::into))
        .collect::<Vec<_>>();
    match on_cli_thread(move || Cli::try_parse_from(line)) {
        Ok(cli) => {
            if let Some(game) = cli.game {
                kjk_game::screens::choose(game);
            }
            let size = cli.size.unwrap_or(scene::HEADLESS_SIZE);
            dispatch(cli, size)
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}

fn dispatch(cli: Cli, size: (u32, u32)) -> ExitCode {
    if let Some(id) = &cli.load
        && (cli.command.is_some() || !saves::valid_id(id))
    {
        eprintln!("--load {id}: a save's id (quick, 0001, k1-03, …), with no other command");
        return ExitCode::from(2);
    }
    if let Some(game) = cli.game {
        if cli.command.is_some() {
            eprintln!(
                "--game {} opens the main menu of {}, so it goes with no other command.",
                game.key(),
                mod_manager::issues::game_name(game)
            );
            return ExitCode::from(2);
        }
        if discover().get(game).is_none() {
            eprintln!(
                "{} is not installed, or kjk cannot find its folder. Start kjk in a window to choose the folder.",
                mod_manager::issues::game_name(game)
            );
            // A plain start opens the setup, which asks for the folder.
            if !cli.plain_start() {
                return ExitCode::from(2);
            }
        }
    }
    match cli.command {
        #[cfg(feature = "checks")]
        Some(Command::Playthrough {
            game,
            module,
            route,
            arrive,
            class,
            globals,
            scripts,
            followers,
            goal_seconds,
            god,
            mighty,
            fair,
            remake,
            stale,
            listen,
            listen_to,
            skills,
            blocks,
            save_to,
            droids,
            build,
            coop,
            coop_netem,
            hybrid,
            mods,
        }) => {
            if coop && let Err(error) = net::netem::Conditions::parse(&coop_netem) {
                eprintln!("--coop-netem: {error}");
                return ExitCode::from(2);
            }
            let build = match build.as_deref().map(std::fs::read_to_string).transpose() {
                Ok(build) => build,
                Err(error) => {
                    eprintln!("--build: {error}");
                    return ExitCode::from(2);
                }
            };
            // A file of goals, or the goals themselves.
            let path = std::path::Path::new(&route);
            let route = match std::fs::read_to_string(path) {
                Ok(text) => text,
                Err(error) if route.contains('/') || route.ends_with(".txt") => {
                    eprintln!("{route}: {error}");
                    return ExitCode::from(2);
                }
                Err(_) => route,
            };
            let god = if god {
                sim::combat::sheet::flags::IMMORTAL
            } else {
                0
            } | if mighty {
                sim::combat::sheet::flags::MIGHTY
            } else {
                0
            };
            match player_sheet(&class).map(|sheet| sim::combat::Sheet {
                flags: sheet.flags | god,
                ..by_hand::with_skills(sheet, &skills)
            }) {
                Ok(sheet) => playthrough::run(
                    &discover(),
                    &playthrough::Options {
                        game,
                        module,
                        arrive,
                        route,
                        sheet,
                        globals,
                        scripts,
                        followers,
                        goal_seconds,
                        fair,
                        remake,
                        stale,
                        listen,
                        listen_to,
                        fail_fast: blocks.fail_fast(),
                        save_to,
                        droids: droids.is_some(),
                        build,
                        coop,
                        coop_netem,
                        hybrid,
                        mods,
                    },
                ),
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::from(2)
                }
            }
        }
        #[cfg(feature = "checks")]
        Some(Command::Chain {
            game,
            routes,
            alone,
            jobs,
            blocks,
            goal_seconds,
            mighty,
            skills,
            bare,
            no_cache,
            dry_run,
            saves,
            droids,
            coop,
            coop_netem,
            hybrid,
        }) => {
            if coop && let Err(error) = net::netem::Conditions::parse(&coop_netem) {
                eprintln!("--coop-netem: {error}");
                return ExitCode::from(2);
            }
            chain::run(
                &discover(),
                &chain::Options {
                    game,
                    routes,
                    alone,
                    jobs: jobs.unwrap_or_else(|| {
                        std::thread::available_parallelism().map_or(2, |cores| cores.get() / 2)
                    }),
                    fail_fast: blocks.fail_fast(),
                    goal_seconds,
                    mighty,
                    skills,
                    bare,
                    cache: !no_cache,
                    dry_run,
                    saves,
                    droids: droids.is_some(),
                    coop,
                    coop_netem,
                    hybrid,
                },
            )
        }
        #[cfg(feature = "probes")]
        Some(Command::Verb(verb)) => verbs::run(verb, cli.size, cli.profile.as_deref()),
        #[cfg(all(feature = "editor_tools", not(feature = "probes")))]
        Some(Command::DetailBake(args)) => editor_tools::detail_bake(args, cli.profile.as_deref()),
        #[cfg(all(feature = "editor_tools", not(feature = "probes")))]
        Some(Command::Collision {
            verb: editor_tools::CollisionTools::Audit(args),
        }) => {
            let profile = match cli_profile::load_flag(cli.profile.as_deref()) {
                Ok(loaded) => loaded,
                Err(code) => return code,
            };
            editor_tools::audit(args, profile.as_deref())
        }
        // A plain start whose games are not all found, or that never had its
        // setup, opens on the setup.
        None if cli.plain_start() && setup::needed(&discover()) => {
            let profile = match cli_profile::load_flag_with_file(cli.profile.as_deref()) {
                Ok(loaded) => loaded,
                Err(code) => return code,
            };
            play_with_context(
                "",
                false,
                size,
                runtime::Scene::Setup { start: false },
                (profile, Vec::new()),
                cli.bake,
            )
        }
        None => {
            let profile = match cli_profile::load_flag_with_file(cli.profile.as_deref()) {
                Ok(loaded) => loaded,
                Err(code) => return code,
            };
            if let Some(id) = cli.load {
                session_flow::load_at_start(id);
            }
            // Without --profile, each game plays its active profile from
            // the mod manager.
            let active = match &profile {
                Some(_) => Vec::new(),
                None => {
                    let active = kjk_game::profile::active_profiles();
                    let profiles = active.iter().map(|(_, loaded)| loaded.clone());
                    installs::play_profiles(profiles.collect());
                    active
                }
            };
            // The main menu's screens open on a thread while the rest starts.
            // They need the profile, so they wait until it is known.
            installs::warm_played();
            kjk_game::screens::open_screens_default();
            play_with_context(
                cli.cmds.as_deref().unwrap_or(""),
                cli.headless,
                size,
                runtime::Scene::Empty,
                (profile, active),
                cli.bake,
            )
        }
        Some(Command::Setup { start }) => play(
            cli.cmds.as_deref().unwrap_or(""),
            cli.headless,
            size,
            runtime::Scene::Setup { start },
        ),
        Some(Command::Module {
            game,
            module,
            cmds,
            headless,
        }) => {
            let profile = match cli_profile::load_flag(cli.profile.as_deref()) {
                Ok(loaded) => loaded,
                Err(code) => return code,
            };
            match viewer::load_module_with(
                &discover(),
                &game,
                &module,
                profile.as_deref(),
                cli.bake.as_deref(),
            ) {
                Ok(loaded) => play(
                    cmds.as_deref().unwrap_or(""),
                    headless,
                    size,
                    runtime::Scene::Loaded(Box::new(loaded)),
                ),
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            }
        }
        Some(Command::DrawPreview { folder }) => {
            let _in_use = mod_manager::trials::in_use(&folder);
            let profile = match cli_profile::load_flag(cli.profile.as_deref()) {
                Ok(Some(loaded)) => loaded,
                Ok(None) => return ExitCode::from(2),
                Err(code) => return code,
            };
            match mod_preview::draw(&folder, &profile) {
                Ok((loaded, script)) => play(
                    &script,
                    true,
                    size,
                    runtime::Scene::Loaded(Box::new(loaded)),
                ),
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            }
        }
        Some(Command::RunTrial { folder, run }) => {
            let Some(path) = cli.profile else {
                return ExitCode::from(2);
            };
            let _in_use = mod_manager::trials::in_use(&folder);
            let profile = match cli_profile::load_flag(Some(&path)) {
                Ok(Some(loaded)) => loaded,
                Ok(None) => return ExitCode::from(2),
                Err(code) => return code,
            };
            match mod_trial::arguments(&folder, run, &profile) {
                Ok(Some(args)) => run_line(&path, args),
                Ok(None) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            }
        }
        Some(Command::View {
            game,
            model,
            module,
            clip,
            clip_from,
            slow,
            loose,
            saber,
            cmds,
            headless,
        }) => match if !game.eq_ignore_ascii_case("ja") {
            let profile = match cli_profile::load_flag(cli.profile.as_deref()) {
                Ok(loaded) => loaded,
                Err(code) => return code,
            };
            viewer::load_model_playing(
                &discover(),
                &game,
                &model,
                module.as_deref(),
                clip.as_deref().map(|clip| (clip, clip_from.as_deref())),
                loose.loose(slow),
                profile.as_deref(),
            )
        } else if model.to_ascii_lowercase().ends_with(".bsp") {
            viewer_ja::load_level(&discover(), &model)
        } else {
            viewer_ja::load(&discover(), &model, clip.as_deref(), saber.as_deref())
        } {
            Ok(loaded) => {
                if let Some(clip) = loaded.models.first().and_then(|model| model.clip.as_ref()) {
                    eprintln!(
                        "clip {} is {:.2} s long, its events {:?}",
                        clip.name, clip.length, clip.events
                    );
                }
                play(
                    cmds.as_deref().unwrap_or(""),
                    headless,
                    size,
                    runtime::Scene::Loaded(Box::new(loaded)),
                )
            }
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        },
        Some(Command::Rig {
            probe,
            game,
            body,
            head,
            moves,
            saber,
            kotor_clip,
            trace,
            hilt,
            color,
            quirks,
            loose,
            cmds,
            headless,
        }) => {
            let game = match game.to_ascii_lowercase().as_str() {
                "k1" => Game::Kotor1,
                "tsl" | "k2" => Game::Kotor2,
                other => {
                    eprintln!("{other}: use k1 or tsl");
                    return ExitCode::FAILURE;
                }
            };
            let options = viewer_rig::Options {
                game,
                loose: loose.loose(1.0),
                probe: &probe,
                body: &body,
                head: &head,
                moves: &moves,
                saber: &saber,
                kotor_clip: &kotor_clip,
                trace: trace.as_deref(),
                kotor_hilt: !hilt.eq_ignore_ascii_case("ja"),
                colors: color.split(',').map(str::trim).collect(),
                quirks,
            };
            match viewer_rig::load(&discover(), &options) {
                Ok(loaded) => play(
                    cmds.as_deref().unwrap_or(""),
                    headless,
                    size,
                    runtime::Scene::Loaded(Box::new(loaded)),
                ),
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            }
        }
        Some(Command::Anim {
            verb: AnimVerb::Audit(args),
        }) => anim_audit::cases::run(&args),
        Some(Command::Games) => games(),
        Some(Command::Installs { json, check }) => installs_report::run(json, check),
        Some(Command::Mdl { cmd }) => cli_mdl::run(cmd),
        Some(Command::Bake { cmd }) => cli_bake::run(cmd),
        Some(Command::Mod { cmd }) => cli_mod::run(cmd, cli.profile.as_deref()),
        Some(Command::Save { cmd }) => cli_save::run(cmd),
        Some(Command::Profile { cmd }) => cli_profile::run(cmd, cli.profile.as_deref()),
        Some(Command::Modules { game, module }) => {
            modules::run(&discover(), &game, module.as_deref())
        }
        Some(Command::Ls {
            game,
            pattern,
            module,
            shadowed,
        }) => resources::ls(
            &discover(),
            &game,
            pattern.as_deref(),
            module.as_deref(),
            shadowed,
        ),
        Some(Command::Sabers { pattern }) => {
            resources::sabers(&discover(), &pattern.unwrap_or("*".into()))
        }
        Some(Command::Fingerprint { game, no_cache }) => {
            fingerprint(&discover(), game.as_deref(), no_cache)
        }
        Some(Command::Show {
            game,
            resource,
            module,
        }) => show::run(&discover(), &game, &resource, module.as_deref()),
        Some(Command::Commands { json }) => commands_verb::run(json),
        Some(Command::Golden { verb }) => match verb {
            GoldenVerb::List => golden_verbs::list(),
            GoldenVerb::Run {
                game,
                only,
                keep,
                json,
            } => golden_verbs::run(&discover(), &game, only.as_deref(), keep, json),
        },
        Some(Command::Rules { game, out }) => rules_page::run(&discover(), &game, out),
        Some(Command::LooseReplay {
            game,
            body,
            record,
            frames,
            dump,
            export,
            against,
        }) => {
            let game = match game.to_ascii_lowercase().as_str() {
                "k1" => Game::Kotor1,
                "tsl" | "k2" => Game::Kotor2,
                other => {
                    eprintln!("{other}: use k1 or tsl");
                    return ExitCode::FAILURE;
                }
            };
            let options = loose_wear::replay::Options {
                body: &body,
                record: &record,
                frames: frames.as_deref(),
                dump: dump.as_deref(),
                export: export.as_deref(),
                against: against.as_deref(),
            };
            let replayed = loose_wear::load::Models::open(&discover(), game)
                .and_then(|mut models| loose_wear::replay::replay(&mut models, &options));
            match replayed {
                Ok(report) => {
                    println!("{}", report.text());
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            }
        }
        Some(Command::Texture {
            game,
            resref,
            module,
            out,
        }) => texture_export::run(&discover(), &game, &resref, module.as_deref(), out),
        Some(Command::ExportRoom {
            module,
            rooms,
            game,
            out,
        }) => room_export::run(&discover(), &game, &module, &rooms, out),
        Some(Command::UnwrapFloors {
            module,
            textures,
            sides,
            game,
            gap,
            out,
        }) => floor_unwrap::run(&discover(), &game, &module, &textures, &sides, gap, &out),
        Some(Command::RoomPart {
            module,
            part,
            from,
            hide,
            game,
            gap,
            out,
        }) => room_part::run(
            &discover(),
            &room_part::Asked {
                game: &game,
                module: &module,
                part: &part,
                from: from.as_deref(),
                hide: &hide,
                gap_m: gap,
                out: &out,
            },
        ),
        Some(Command::BakeWalls {
            module,
            game,
            out,
            per_room,
            from,
        }) => {
            let profile = match cli_profile::load_flag(cli.profile.as_deref()) {
                Ok(loaded) => loaded,
                Err(code) => return code,
            };
            wall_bake_cli::run(
                &discover(),
                &wall_bake_cli::Asked {
                    game: &game,
                    module: &module,
                    out: out.as_deref(),
                    per_room,
                    from: from.as_deref(),
                },
                profile.as_deref(),
            )
        }
        Some(Command::BakeFloor {
            module,
            game,
            out,
            silt_rule,
            silt_walls,
            silt_contact,
        }) => {
            let profile = match cli_profile::load_flag(cli.profile.as_deref()) {
                Ok(loaded) => loaded,
                Err(code) => return code,
            };
            floor_bake_cli::run(
                &discover(),
                (&game, &module),
                profile.as_deref(),
                out.as_deref(),
                silt_rule.as_deref(),
                silt_walls,
                silt_contact,
            )
        }
        Some(Command::BakeHanging { module, game, out }) => {
            let profile = match cli_profile::load_flag(cli.profile.as_deref()) {
                Ok(loaded) => loaded,
                Err(code) => return code,
            };
            hanging_bake_cli::run(
                &discover(),
                (&game, &module),
                profile.as_deref(),
                out.as_deref(),
            )
        }
        Some(Command::BakeImpostors {
            module,
            kind,
            game,
            out,
        }) => {
            let profile = match cli_profile::load_flag(cli.profile.as_deref()) {
                Ok(loaded) => loaded,
                Err(code) => return code,
            };
            impostor_bake_cli::run(
                &discover(),
                (&game, &module),
                kind.as_deref(),
                profile.as_deref(),
                out.as_deref(),
            )
        }
        Some(Command::SkyShips {
            module,
            game,
            rooms,
            out,
        }) => {
            let made = sky_ships_cli::made(&discover(), &game, &module, &rooms).and_then(
                |(text, about)| match &out {
                    None => {
                        println!("{text}");
                        Ok(about)
                    }
                    Some(path) => std::fs::write(path, &text)
                        .map(|()| format!("wrote {}: {about}", path.display()))
                        .map_err(|error| format!("{}: {error}", path.display())),
                },
            );
            match made {
                Ok(about) => {
                    eprintln!("sky-ships: {about}");
                    ExitCode::SUCCESS
                }
                Err(why) => {
                    eprintln!("sky-ships: {why}");
                    ExitCode::FAILURE
                }
            }
        }
        Some(Command::Distance { verb }) => {
            let profile = match cli_profile::load_flag(cli.profile.as_deref()) {
                Ok(loaded) => loaded,
                Err(code) => return code,
            };
            distance_cli::run(&discover(), verb, profile.as_deref(), cli.profile)
        }
        Some(Command::RockSeams {
            module,
            game,
            cams,
            most,
            near,
        }) => {
            let profile = match cli_profile::load_flag(cli.profile.as_deref()) {
                Ok(loaded) => loaded,
                Err(code) => return code,
            };
            rock_seams_cli::run(
                &discover(),
                (&game, &module),
                profile.as_deref(),
                cams.as_deref(),
                most,
                near.map(|n| (bevy::math::Vec3::new(n[0], n[1], n[2]), n[3])),
            )
        }
        Some(Command::WallRoom { module, game }) => {
            let profile = match cli_profile::load_flag(cli.profile.as_deref()) {
                Ok(loaded) => loaded,
                Err(code) => return code,
            };
            wall_room_cli::run(&discover(), (&game, &module), profile.as_deref())
        }
        Some(Command::BarkTrunks { module, game }) => {
            let profile = match cli_profile::load_flag(cli.profile.as_deref()) {
                Ok(loaded) => loaded,
                Err(code) => return code,
            };
            bark_trunks_cli::run(&discover(), (&game, &module), profile.as_deref())
        }
        Some(Command::ExportModel {
            models,
            module,
            game,
            out,
        }) => room_export::run_models(&discover(), &game, module.as_deref(), &models, out),
        #[cfg(feature = "editor_tools")]
        Some(Command::TryScript {
            game,
            module,
            script,
            on,
            seconds,
            debug,
            all,
        }) => {
            let profile = match cli_profile::load_flag(cli.profile.as_deref()) {
                Ok(loaded) => loaded,
                Err(code) => return code,
            };
            script_try::run(
                &discover(),
                (&game, &module, &script),
                on.as_deref(),
                seconds,
                (debug.as_deref(), all),
                profile.as_deref(),
            )
        }
        #[cfg(feature = "editor_tools")]
        Some(Command::TryConversation {
            game,
            module,
            dialog,
            on,
            picks,
            seconds,
        }) => {
            let profile = match cli_profile::load_flag(cli.profile.as_deref()) {
                Ok(loaded) => loaded,
                Err(code) => return code,
            };
            talk_run::try_conversation(
                &discover(),
                &game,
                &module,
                (&dialog, &on),
                picks,
                seconds,
                profile.as_deref(),
            )
        }
        Some(Command::Extract {
            game,
            resource,
            module,
            out,
        }) => resources::extract(&discover(), &game, &resource, module.as_deref(), out),
        Some(Command::Import {
            game,
            force,
            module,
        }) => import_verbs::import(&discover(), &game, force, &module),
        Some(Command::Movie { verb }) => match verb {
            MovieVerb::Check => movie_verbs::check(),
            MovieVerb::Compare {
                game,
                names,
                frames,
            } => movie_verbs::compare(&discover(), &game, &names, frames),
            MovieVerb::Import { game, names } => movie_verbs::import(&discover(), &game, &names),
        },
        Some(Command::Coop { verb }) => match verb {
            CoopVerb::Digests {
                module,
                game,
                arrival,
                players,
                no_ja,
                json,
            } => coop_digests::run(
                &discover(),
                &game,
                &module,
                arrival.as_deref(),
                players,
                no_ja,
                json,
            ),
        },
        Some(Command::Report { verb }) => match verb {
            ReportVerb::Show { zip } => report_verbs::show(&zip),
            ReportVerb::Replay {
                zip,
                to_tick,
                headless,
                ignore_data,
            } => report_verbs::replay(&zip, to_tick, headless, ignore_data),
            #[cfg(feature = "probes")]
            ReportVerb::Original { zip, start, run } => {
                original_verbs::report(&discover(), &zip, *start, &run.options())
            }
        },
        #[cfg(feature = "probes")]
        Some(Command::Saves { verb }) => match verb {
            SavesVerb::Capture { tag, game, from } => {
                saves_verbs::capture(&discover(), &tag, &game, &from)
            }
            SavesVerb::Check { corpus } => saves_verbs::check(&discover(), corpus.as_deref()),
        },
        Some(Command::Lighting { verb }) => match verb {
            LightingVerb::Check {
                manifest,
                game,
                json,
            } => lighting_verbs::check(&manifest, game.as_deref(), json),
            LightingVerb::Install {
                manifest,
                zip,
                json,
            } => lighting_verbs::install(&manifest, &zip, json),
            LightingVerb::Refresh { manifest, json } => lighting_verbs::refresh(&manifest, json),
            LightingVerb::Status { json } => lighting_verbs::status(json),
            LightingVerb::Remove { game, json } => lighting_verbs::remove(&game, json),
            #[cfg(feature = "probes")]
            LightingVerb::Pack {
                game,
                folder,
                out,
                label,
                round,
            } => lighting_pack::run(&game, &folder, &out, &label, round.as_deref()),
            #[cfg(feature = "probes")]
            LightingVerb::Sweep { game, module, set } => {
                lighting_sweep::run(&discover(), &game, &module, &set)
            }
            #[cfg(feature = "probes")]
            LightingVerb::Restamp { manifest, zip, out } => {
                lighting_pack::restamp(&manifest, &zip, &out)
            }
        },
        Some(Command::Store { verb }) => match verb {
            StoreVerb::Path => store_verbs::path(),
            StoreVerb::Du => store_verbs::du(),
            StoreVerb::Gc { days, dry_run } => store_verbs::gc(days, dry_run),
            StoreVerb::Check => store_verbs::check(),
        },
        Some(Command::Play(args)) => cli_play::run(*args, size, cli.profile.as_deref(), cli.bake),
        Some(Command::Host(args)) => cli_host::run(*args, size, cli.profile.as_deref(), cli.bake),
        Some(Command::Join(args)) => cli_join::run(args, size, cli.profile.as_deref(), cli.bake),
    }
}

/// Runs `script` in a window that opens at once on the loading screen (of
/// `module`, when known) while `load` makes the session on a thread
/// (`session_flow::launch`): the script starts once it is in, and a session
/// that does not load ends the run with why.
fn launch(
    script: &str,
    headless: bool,
    size: (u32, u32),
    module: Option<&str>,
    profile: Option<(
        std::path::PathBuf,
        std::sync::Arc<kjk_game::profile::LoadedProfile>,
    )>,
    bake: Option<std::path::PathBuf>,
    load: impl FnOnce() -> Result<play::Loaded, String> + Send,
) -> ExitCode {
    let (launching, launched) = session_flow::launch(module);
    std::thread::scope(|scope| {
        scope.spawn(|| launching.ready(load()));
        play_with_context(
            script,
            headless,
            size,
            runtime::Scene::Launch(launched),
            (profile, Vec::new()),
            bake,
        )
    })
}

static ENGINE: std::sync::OnceLock<sim::Engine> = std::sync::OnceLock::new();
static VEHICLE_VIEWS: std::sync::OnceLock<VehicleViews> = std::sync::OnceLock::new();

/// What this program consists of: its combat, its vehicles (the feature `vehicles`), its star
/// systems (the feature `space`) and the crates of a project ([`Program::parts`]).
///
/// # Panics
///
/// Panics when two of the crates of kjk have the same name or a record of kjk is
/// wrong. Every start of the program would do this, so no such build is released.
pub fn engine() -> &'static sim::Engine {
    ENGINE.get_or_init(|| engine_with(&[]).unwrap_or_else(|error| panic!("{error}")))
}

/// The crates of kjk and then `parts`.
pub fn engine_with(parts: &[sim::Register]) -> Result<sim::Engine, sim::EngineError> {
    let own: &[sim::Register] = &[
        combat_builtin::register,
        faction_builtin::register,
        #[cfg(feature = "vehicles")]
        vehicle_builtin::register,
        #[cfg(feature = "space")]
        space_builtin::register,
        #[cfg(feature = "space")]
        space_kotor::register,
    ];
    sim::Engine::of(own.iter().chain(parts).copied())
}

/// Adds the views of vehicles that `views` names.
fn add_vehicle_views(app: &mut bevy::prelude::App, views: VehicleViews) {
    if views.drawing {
        app.add_plugins(game_vehicles::VehicleDrawingPlugin::<
            game_render::render_hub::Hub,
        >::default());
    }
    if views.hud {
        app.add_plugins(game_vehicles::VehicleHudPlugin);
    }
    if views.cameras {
        app.add_plugins(kjk_game::hud_api::VehicleCameraPlugin);
    }
}

/// Gives the simulation and the game what this build consists of.
fn set_engine() {
    sim::set_default_stage_plugins(builtin_stage_plugins());
    kjk_game::installs::set_engine(engine().clone());
}

/// Built-in stage plugins registered into `sim`'s tick schedule by `kjk`.
pub fn builtin_stage_plugins() -> std::sync::Arc<[std::sync::Arc<dyn sim::SimPlugin>]> {
    engine().stages()
}

/// Built-in native combat modes compiled into this build of `kjk`.
pub fn builtin_combat_modes() -> sim::CombatModeRegistry {
    engine().combat_modes().clone()
}

fn play(script: &str, headless: bool, size: (u32, u32), scene: runtime::Scene) -> ExitCode {
    play_with_context(script, headless, size, scene, (None, Vec::new()), None)
}

/// A loaded profile and the file it came from.
type ProfileFile = (
    std::path::PathBuf,
    std::sync::Arc<kjk_game::profile::LoadedProfile>,
);

fn play_with_context(
    script: &str,
    headless: bool,
    size: (u32, u32),
    scene: runtime::Scene,
    (profile, active_profiles): (Option<ProfileFile>, Vec<ProfileFile>),
    bake: Option<std::path::PathBuf>,
) -> ExitCode {
    let commands = match cmds_script(script) {
        Ok(commands) => commands,
        Err(error) => {
            eprintln!("--cmds: {error}");
            return ExitCode::from(2);
        }
    };
    let restart_profile = profile.as_ref().map(|(path, _)| path.clone());
    let restart_bake = bake.clone();
    let plugins: Option<runtime::AddPlugins> = match &scene {
        runtime::Scene::Empty | runtime::Scene::Launch(_) => {
            Some(Box::new(|app: &mut bevy::prelude::App| {
                #[cfg(feature = "combat-action")]
                app.add_plugins(game_action_hud::ActionHudPlugin);
                #[cfg(feature = "combat-rtwp")]
                app.add_plugins(game_rtwp_hud::RtwpPlugin);
                add_vehicle_views(
                    app,
                    VEHICLE_VIEWS
                        .get()
                        .copied()
                        .unwrap_or_else(Default::default),
                );
            }))
        }
        runtime::Scene::Sim(_) => {
            #[cfg(feature = "combat-action")]
            {
                Some(Box::new(|app: &mut bevy::prelude::App| {
                    app.add_plugins(game_action_hud::ActionSimPlugin);
                }))
            }
            #[cfg(not(feature = "combat-action"))]
            {
                None
            }
        }
        _ => None,
    };
    let options = runtime::RunOptions {
        commands,
        script: script.to_string(),
        headless,
        size,
        games: Box::new(|| games_manifest(&discover())),
        scene,
        plugins,
        asks_before_closing: false,
        tool_window: None,
        sound: false,
        profile,
        active_profiles,
        bake,
        combat_modes: builtin_combat_modes(),
    };
    let exit = runtime::run(options);
    if setup::finished() && !headless {
        let error = setup::restart();
        eprintln!("on to the main menu: {error}");
    }
    if session_flow::to_menu() && !headless {
        let error =
            session_flow::restart_into_menu(restart_profile.as_deref(), restart_bake.as_deref());
        eprintln!("back to the main menu: {error}");
    }
    match exit {
        AppExit::Success => ExitCode::SUCCESS,
        AppExit::Error(code) => ExitCode::from(code.get()),
    }
}

fn fingerprint(discovery: &vfs::Discovery, game: Option<&str>, no_cache: bool) -> ExitCode {
    let games: Vec<Game> = match game {
        None => Game::ALL.to_vec(),
        Some(key) => match Game::from_key(key) {
            Some(game) => vec![game],
            None => {
                eprintln!("unknown game {key:?}: use k1, tsl or ja");
                return ExitCode::from(2);
            }
        },
    };
    let mut failed = false;
    for game in games {
        let Some(install) = discovery.get(game) else {
            outln!("{}: not found (set {})", game.key(), game.env_var());
            continue;
        };
        let started = std::time::Instant::now();
        let cache = fingerprint_cache(game);
        let result = DirIndex::of_install(install).and_then(|index| {
            vfs::fingerprint::fingerprint(game, &index, (!no_cache).then_some(cache.as_path()))
        });
        match result {
            Ok(print) => {
                outln!("{} {}", game.key(), print.digest);
                outln!(
                    "  {} files, {} bytes; {} hashed, {} from cache; {:.1} s",
                    print.files,
                    print.bytes,
                    print.hashed,
                    print.cached,
                    started.elapsed().as_secs_f64()
                );
                for (group, (digest, count)) in &print.groups {
                    outln!("  {group}: {} ({count} files)", &digest[..16]);
                }
            }
            Err(error) => {
                outln!("{}: {error}", game.key());
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn games() -> ExitCode {
    let discovery = discover();
    for game in Game::ALL {
        let Some(install) = discovery.get(game) else {
            outln!("{}: not found (set {})", game.key(), game.env_var());
            continue;
        };
        let source = match &install.source {
            Source::Env(var) => format!("env {var}"),
            Source::SteamLibrary(library) => format!("steam library {}", library.display()),
            Source::GogDefault => "gog default".to_string(),
        };
        outln!("{}: {}", game.key(), install.root.display());
        outln!("    source: {source}");
        outln!("    store: {:?}", install.store);
        outln!("    data root: {}", install.data_root.display());
        outln!("    markers: {}", install.markers.join(" "));
        if let Some(note) = install.workshop_note(None) {
            outln!("    workshop: {note}");
        }
        if let Some(note) = install.ja_mod_note() {
            outln!("    mod: {note}");
        }
        match DirIndex::of_install(install) {
            Ok(index) => {
                outln!("    files: {}", index.len());
                for item in index.workshop() {
                    outln!("    {}: {} files", item.label(), item.files.len());
                }
                for collision in index.collisions() {
                    outln!(
                        "    case collision: {} (kept {}, ignored {})",
                        collision.key,
                        collision.kept.display(),
                        collision.ignored.display()
                    );
                }
            }
            Err(error) => outln!("    files: cannot index: {error}"),
        }
    }
    for refusal in &discovery.refusals {
        outln!(
            "refused {} at {} ({:?}): {}",
            refusal.game.key(),
            refusal.path.display(),
            refusal.source,
            refusal.reason
        );
    }
    ExitCode::SUCCESS
}
