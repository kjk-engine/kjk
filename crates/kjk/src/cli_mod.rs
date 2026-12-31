//! `kjk mod`: Tier-1 mod scaffolding (`new`), offline schema/rule/record/conflict
//! validation (`check`), and semantic virtual-vs-legacy parity diffs (`legacy-parity`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use fmt_odyssey::ResType;
use kjk_game::profile::{LoadedProfile, PausedLayer, apply_rule_files};
use mod_manager::ErrorCode;
use mod_manager::issues::{count, game_name};
use record::{
    ModManifest, PowerShape, RecordId, RecordPatch, SaberStyle, scan_static_conflicts,
    styles_allowed, validate_patch_offline,
};
use rules::RuleBook;
use serde_json::json;
use sim::combat::mod_powers::{self, Declared, Defined};
use vfs::check_time::CheckTime;
use vfs::kjkm::MAX_ENTRY_UNCOMPRESSED;
use vfs::profile::{LayerKind, Profile, ProfileLayer};
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Game};

use crate::cli_manager;
use crate::mod_find::{FindKind, FindWish};
use crate::mod_reports::{self, CHECK_TEXT, WORK_TEXT};
use crate::mod_templates::{self, NewMod, TemplateKind};

pub use crate::mod_templates::ModTemplate;

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum OutputFormat {
    Text,
    Json,
}

#[derive(clap::Subcommand)]
pub enum ModCommand {
    /// Prints the guides for makers of mods: how to make a mod, models and
    /// pictures, records, the rules, the menus, code, and the skill for an AI.
    Guide {
        /// The guide. Without it, kjk lists the guides.
        topic: Option<String>,
        /// The number of a section, or words of its heading. In the guide
        /// rules it is the name of a part, such as movement.ground, or words
        /// that a rule must have, such as "running speed".
        section: Option<String>,
        /// Print one JSON object.
        #[arg(long)]
        json: bool,
    },
    /// Looks up the names of things in your game, for somebody who makes a mod:
    /// items, looks of characters, Force powers, sounds, models, areas, what
    /// stands in an area, and the functions of scripts.
    Find {
        /// What to look for.
        #[arg(value_enum)]
        kind: FindKind,
        /// Words that an entry must have, such as "blaster pistol", a tag, a
        /// template or a row number. For places it names the thing that a new
        /// character stands near. Without it, the answer has the first
        /// entries.
        #[arg(default_value = "")]
        text: String,
        /// The game, `k1` or `tsl`.
        #[arg(long)]
        game: String,
        /// The code of the area's module, such as tar_m02ac. `kjk mod find
        /// modules "upper city"` finds it by the name of the area.
        #[arg(long)]
        module: Option<String>,
        /// Print one JSON object.
        #[arg(long)]
        json: bool,
        /// Who asks. The default is the KJK_ACTOR variable, or "Command
        /// line". In an AI coding tool it is "An AI".
        #[arg(long)]
        actor: Option<String>,
    },
    /// Makes a small mod that works at once, from a template. A mod in My mods
    /// is also added to the end of the active profile and turned on.
    New {
        /// The new mod's ID, such as my-mod, which makes the mod in My mods
        /// (<kjk>/studio/projects/<id>). A path with a folder in it, such as
        /// ./my-mod, makes the mod there. The folder must not contain files.
        dir: PathBuf,
        /// What the mod is about.
        #[arg(long, value_enum)]
        template: ModTemplate,
        /// Which kind of mod the templates item, saber and conversation make.
        #[arg(long, value_enum)]
        kind: Option<TemplateKind>,
        /// Target game key (`k1`, `tsl`, or `ja`).
        #[arg(long, default_value = "k1")]
        game: String,
        /// The mod's ID. It can have lowercase letters, digits, dots,
        /// underscores and hyphens. The default is the name of the folder.
        #[arg(long)]
        id: Option<String>,
        /// The name that players see. The default is the mod's ID.
        #[arg(long)]
        name: Option<String>,
        /// Your name as other players see it, for `authors` in mod.toml.
        /// Without it, the list is empty, and you can write the name later.
        #[arg(long)]
        author: Option<String>,
        /// Leave the profile as it is.
        #[arg(long)]
        no_add: bool,
        /// Do not start a git repository in the new folder. When the folder is
        /// already in a git repository, kjk does not start another one.
        #[arg(long)]
        no_git: bool,
        /// Refuse the command when the mods changed after this revision, which
        /// is the rev of an earlier answer.
        #[arg(long, value_name = "REV")]
        expect_rev: Option<u64>,
        /// Print what the command would do, and make nothing.
        #[arg(long)]
        dry_run: bool,
        /// Print one JSON object.
        #[arg(long)]
        json: bool,
        /// Who runs the command, for the history of the mods. The new mod
        /// does not have this name. The default is the KJK_ACTOR variable, or
        /// "Command line". In an AI coding tool it is "An AI". Unless it is
        /// "You", the folder must be in My mods or in the Downloads folder.
        #[arg(long)]
        actor: Option<String>,
    },
    /// Adds what the folder of a mod needs for git and for other people, when
    /// it is not there: README.md, CHANGELOG.md, .gitignore, .gitattributes and
    /// a git repository. It changes no file that is there.
    Init {
        /// The folder with the mod.toml of the mod, or the ID of a mod in My
        /// mods. The default is the folder that you are in.
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// Do not start a git repository.
        #[arg(long)]
        no_git: bool,
        /// Print one JSON object.
        #[arg(long)]
        json: bool,
        /// Who runs the command. The default is the KJK_ACTOR variable, or
        /// "Command line". In an AI coding tool it is "An AI".
        #[arg(long)]
        actor: Option<String>,
    },
    /// Checks a mod or a profile for errors and warnings.
    Check {
        /// A mod folder, its `mod.toml`, the ID of a mod in My mods, or a
        /// profile. Name a profile by the path of its `.toml` file or by its
        /// slug, such as default-k1.
        path: PathBuf,
        /// Output format (`text` or `json`).
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
        /// Shorthand for `--format json`.
        #[arg(long = "json", conflicts_with = "format")]
        json: bool,
        /// Treat warnings as errors, such as two mods that change the same
        /// field of a record. The command then ends with the exit code 2.
        #[arg(long)]
        strict: bool,
    },
    /// Draws pictures of a mod's items, characters, models and textures from
    /// several sides, without a window. The blades of a lightsaber are lit.
    Preview {
        /// The mod: a folder, or the name or ID of a mod in My mods or in the
        /// library.
        #[arg(value_name = "MOD")]
        dir: PathBuf,
        /// One item, character, placeable, model or texture, of the mod or of
        /// the game, or look:ROW for the look in this row of appearance.2da.
        /// Commas separate up to 8 names. Without a name, the pictures show
        /// everything that the mod has.
        name: Option<String>,
        /// How many pictures show each thing, from as many sides.
        #[arg(long, default_value_t = crate::mod_preview::TURN)]
        turn: u32,
        /// Write this texture of the game as a flat picture, as it is without
        /// the mod.
        #[arg(long, value_name = "TEXTURE", conflicts_with = "name")]
        stock: Option<String>,
        /// Use the other mods of the active profile too. A mod that needs
        /// other mods needs this.
        #[arg(long)]
        in_profile: bool,
        /// The folder for the pictures. Without it, they go to a folder that
        /// kjk empties by itself.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Print one JSON object.
        #[arg(long)]
        json: bool,
        /// Who asks. The default is the KJK_ACTOR variable, or "Command
        /// line". In an AI coding tool it is "An AI".
        #[arg(long)]
        actor: Option<String>,
    },
    /// Tries a mod in the game without a window, and takes pictures. It puts an
    /// item of the mod into the hand of a character in a test area, casts a
    /// Force power, plays a conversation, runs a script, or shows an area or
    /// the menus. Without an option it tries the first thing that the mod adds,
    /// or starts a new game when it cannot tell what to show. The game has only
    /// this mod and the mods that it needs, and it ends by itself.
    Try {
        /// The mod: a folder, or the name or ID of a mod in My mods or in the
        /// library.
        #[arg(value_name = "MOD")]
        dir: PathBuf,
        /// Give the player this item, as TEMPLATE or TEMPLATE=COUNT. The
        /// character holds or wears the first one. Of two weapons for one
        /// hand, the character holds one in each hand. Repeatable.
        #[arg(long, value_name = "ITEM")]
        give: Vec<String>,
        /// Cast this Force power at an enemy. It is a label or a row number of
        /// spells.2da.
        #[arg(long)]
        power: Option<String>,
        /// Talk to the character or the object with this tag. The answer has
        /// every line, every script and every journal entry.
        #[arg(long, value_name = "TAG")]
        talk: Option<String>,
        /// The player's replies, by their place among those offered, from 1,
        /// such as 2,1. The first reply is the default.
        #[arg(long, value_delimiter = ',', requires = "talk")]
        picks: Vec<u8>,
        /// Start with this entry of a quest in the journal, TAG=ENTRY.
        /// Repeatable.
        #[arg(long = "quest", value_name = "TAG=ENTRY", requires = "talk")]
        quests: Vec<String>,
        /// Run this script once, and print every function that it called.
        #[arg(long, conflicts_with_all = ["give", "power", "talk"])]
        script: Option<String>,
        /// The tag of the object that the script runs for. The default is the
        /// player.
        #[arg(long, value_name = "TAG", requires = "script")]
        on: Option<String>,
        /// The module for the conversation or the script, such as tar_m02aa.
        /// Without another option, the pictures show the area of this module.
        #[arg(long)]
        module: Option<String>,
        /// Show the main menu, the screen while the player plays, and the
        /// equipment, inventory, character, journal and options screens.
        #[arg(long, conflicts_with_all = ["give", "power", "talk", "script", "module"])]
        menus: bool,
        /// Where the game starts. With --window, a new game starts at the main
        /// menu.
        #[arg(long, value_enum, conflicts_with_all = ["talk", "script", "module", "menus"])]
        start: Option<crate::mod_trial::Start>,
        /// Use the other mods of the active profile too. Without it, the game
        /// has only this mod and the mods that it needs.
        #[arg(long)]
        in_profile: bool,
        /// Open the game in a window, for a person who wants to play. An AI
        /// uses this only when the player asks for it.
        #[arg(long)]
        window: bool,
        /// The folder for the pictures. Without it, they go to a folder that
        /// kjk empties by itself.
        #[arg(long, conflicts_with = "window")]
        out: Option<PathBuf>,
        /// Print one JSON object.
        #[arg(long)]
        json: bool,
        /// Who asks. The default is the KJK_ACTOR variable, or "Command
        /// line". In an AI coding tool it is "An AI".
        #[arg(long)]
        actor: Option<String>,
    },
    /// Converts a mod's models (`models/*.glb`) and pictures
    /// (`textures/*.png`) ahead of time, and builds its WASM modules from the
    /// Rust crates in `wasm/` and `view_wasm/`. kjk also converts models and
    /// pictures by itself when it loads the mod.
    Build {
        /// Mod folder containing `mod.toml`. A bare name that is no folder
        /// here is the ID of a mod in My mods, as in `kjk mod check`.
        dir: PathBuf,
        /// Output format (`text` or `json`).
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
        /// Shorthand for `--format json`.
        #[arg(long = "json", conflicts_with = "format")]
        json: bool,
        /// Who asks. The default is the KJK_ACTOR variable, or "Command
        /// line". In an AI coding tool it is "An AI".
        /// An AI that names itself here may use only a mod in My mods.
        #[arg(long)]
        actor: Option<String>,
    },
    /// Drive the vehicles of a mod over flat ground, or fly them through empty
    /// space, and measure their speed, their turns and their way to a stop.
    Drive {
        /// The mod's folder. Without it the vehicles of kjk are driven.
        dir: Option<PathBuf>,
        /// Only this vehicle, by its id (`my_mod:vehicle/my_speeder`) or by its
        /// name in it (`my_speeder`).
        #[arg(long)]
        vehicle: Option<String>,
        /// The length of a tick in milliseconds. The game uses 8.
        #[arg(long, default_value_t = 8, value_parser = clap::value_parser!(u32).range(1..=100))]
        msec: u32,
        /// Output format (`text` or `json`).
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
        /// Shorthand for `--format json`.
        #[arg(long = "json", conflicts_with = "format")]
        json: bool,
    },
    /// Play the ship fights of a mod without a player, and tell how they went. The ship
    /// of the players flies by itself, and its crew fires the turrets.
    Fight {
        /// The mod's folder.
        dir: PathBuf,
        /// Only this fight, by its id (`my_mod:encounter/my_fight`) or by its name in it
        /// (`my_fight`).
        #[arg(long)]
        fight: Option<String>,
        /// How many times each fight is played. Every time goes differently.
        #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u32).range(1..=1000))]
        runs: u32,
        /// After how many seconds a fight without an end is stopped.
        #[arg(long, default_value_t = 600, value_parser = clap::value_parser!(u32).range(1..=3600))]
        seconds: u32,
        /// Output format (`text` or `json`).
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
        /// Shorthand for `--format json`.
        #[arg(long = "json", conflicts_with = "format")]
        json: bool,
    },
    /// Lists every event of a recorded game, such as who died, who took off and what a mod
    /// changed. The game is replayed for it, so the list has no gaps.
    Audit(crate::cli_mod_audit::AuditArgs),
    /// Write the schema of the records of vehicles and star systems, from which an
    /// editor shows the fields of a record and marks mistakes.
    Schemas {
        /// The folder to write it into, such as the mod's folder.
        dir: PathBuf,
        /// Print one JSON object.
        #[arg(long)]
        json: bool,
    },
    /// Benchmark sim step/rewind cost (and optional `[wasm]` / `[view_wasm]` mod overhead).
    Bench {
        /// Optional path to a mod folder or `mod.toml` (omit for unmodded baseline only).
        path: Option<PathBuf>,
        /// Number of timed simulation ticks per run (after warm-up).
        #[arg(long, default_value_t = 1250)]
        ticks: u64,
        /// Number of alternating benchmark runs.
        #[arg(long, default_value_t = 7)]
        runs: usize,
        /// Number of ticks rewound and re-predicted per run.
        #[arg(long, default_value_t = 50)]
        rewind: u64,
        /// Number of actors in the proving-ground crowd (minimum 4).
        #[arg(long, default_value_t = 40)]
        actors: u32,
        /// Output format (`text` or `json`).
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
        /// Shorthand for `--format json`.
        #[arg(long = "json", conflicts_with = "format")]
        json: bool,
    },
    /// Compare a virtual/patched mod directory semantically against a legacy reference folder.
    LegacyParity {
        /// Materialized virtual overlay or patched source directory.
        source: PathBuf,
        /// Reference directory (for example a HoloPatcher/TSLPatcher patched folder).
        #[arg(long)]
        against: PathBuf,
        /// Only compare files present in `source` (ignore untouched files in `against`).
        #[arg(long)]
        only_source: bool,
        /// Output format (`text` or `json`).
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
        /// Shorthand for `--format json`.
        #[arg(long = "json", conflicts_with = "format")]
        json: bool,
    },
    /// Run automated mod verification checks (stateless sandbox, determinism, rollback, view WASM).
    Test {
        /// Path to a mod folder or `.kjkmod` archive.
        path: PathBuf,
        #[arg(long)]
        verify_stateless: bool,
        /// Play a short fight with the mod in two new games and compare them.
        #[arg(long)]
        verify_determinism: bool,
        /// Go back to the middle of that fight, play the second half again and compare.
        #[arg(long)]
        verify_rollback: bool,
        #[arg(long)]
        verify_view: bool,
        /// Output format (`text` or `json`).
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
        /// Shorthand for `--format json`.
        #[arg(long = "json", conflicts_with = "format")]
        json: bool,
    },
    /// Generate a fresh Ed25519 signing keypair for `.kjkmod` archives.
    Keygen {
        /// Destination path for the keypair TOML file.
        #[arg(long)]
        out: PathBuf,
        /// Output format (`text` or `json`).
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
        /// Shorthand for `--format json`.
        #[arg(long = "json", conflicts_with = "format")]
        json: bool,
    },
    /// Pack a mod folder into one `.kjkmod` file, and sign it when you name a
    /// key. This is optional, because players can install the folder itself or
    /// a .zip file of it.
    #[command(after_help = crate::cli_mod_pkg::pack_limits_text())]
    Pack {
        /// Mod folder containing `mod.toml`. A bare name that is no folder
        /// here is the ID of a mod in My mods, as in `kjk mod check`.
        dir: PathBuf,
        /// Output `.kjkmod` file path. The default is `dist/<id>-<version>.kjkmod`
        /// in the mod's folder, and the folder `dist` is not part of the mod.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Compression method (`store`, `deflate`, or `lz4`).
        #[arg(long, value_enum, default_value_t = crate::cli_mod_pkg::PackCompression::Deflate)]
        compression: crate::cli_mod_pkg::PackCompression,
        /// Optional Ed25519 key file to sign the archive immediately after packing.
        #[arg(long)]
        key: Option<PathBuf>,
        /// Output format (`text` or `json`).
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
        /// Shorthand for `--format json`.
        #[arg(long = "json", conflicts_with = "format")]
        json: bool,
        /// Who asks. The default is the KJK_ACTOR variable, or "Command
        /// line". In an AI coding tool it is "An AI".
        /// An AI that names itself here may use only My mods, the library and
        /// the Downloads folder.
        #[arg(long)]
        actor: Option<String>,
    },
    /// Sign an existing `.kjkmod` archive with an Ed25519 secret key (`SIG1` trailer).
    Sign {
        /// Path to the `.kjkmod` archive.
        archive: PathBuf,
        /// Path to the Ed25519 signing key file.
        #[arg(long)]
        key: PathBuf,
        /// Optional output path (overwrites `archive` in place if omitted).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Output format (`text` or `json`).
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
        /// Shorthand for `--format json`.
        #[arg(long = "json", conflicts_with = "format")]
        json: bool,
    },
    /// Verify a `.kjkmod` archive's integrity, manifest, Ed25519 signature, and trust ring/TOFU.
    Verify {
        /// Path to the `.kjkmod` archive.
        archive: PathBuf,
        /// Optional path to `trust_ring.toml`.
        #[arg(long)]
        trust_ring: Option<PathBuf>,
        /// Optional path to local TOFU `trusted_keys.toml`.
        #[arg(long)]
        trusted_keys: Option<PathBuf>,
        /// Pin a new unpinned valid signing key into `--trusted-keys` (TOFU).
        #[arg(long)]
        trust_tofu: bool,
        /// Output format (`text` or `json`).
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
        /// Shorthand for `--format json`.
        #[arg(long = "json", conflicts_with = "format")]
        json: bool,
    },
    #[command(flatten)]
    Manage(cli_manager::ManageCommand),
}

/// Runs a `kjk mod` command. `profile` is the global `--profile` flag.
pub(crate) fn run(cmd: ModCommand, profile: Option<&Path>) -> ExitCode {
    // Who asked, and which parts of the report quote the mod.
    let mut told: (Option<String>, &[&'static str]) = (None, &[]);
    let (code, is_json, output) = match cmd {
        ModCommand::Manage(cmd) => return cli_manager::run(cmd, profile),
        ModCommand::Guide {
            topic,
            section,
            json,
        } => return cli_manager::guide(topic.as_deref(), section.as_deref(), json),
        ModCommand::Find {
            kind,
            text,
            game,
            module,
            json,
            actor,
        } => {
            let wish = FindWish {
                kind,
                text,
                game,
                module,
            };
            return cli_manager::find(&wish, actor, json);
        }
        ModCommand::New {
            dir,
            template,
            kind,
            game,
            id,
            name,
            author,
            no_add,
            no_git,
            expect_rev,
            dry_run,
            json,
            actor,
        } => {
            let wish = crate::mod_making::NewWish {
                dir,
                template,
                kind,
                game,
                id,
                name,
                author,
                git: !no_git,
                add: !no_add,
                profile: None,
                expect_rev,
                dry_run,
            };
            return cli_manager::new_mod(wish, actor, json, profile);
        }
        ModCommand::Init {
            dir,
            no_git,
            json,
            actor,
        } => return cli_manager::init_mod(&dir, !no_git, actor, json),
        ModCommand::Preview {
            dir,
            name,
            turn,
            stock,
            in_profile,
            out,
            json,
            actor,
        } => {
            let wish = crate::mod_preview::PreviewWish {
                dir,
                name,
                stock,
                turn,
                in_profile,
                out,
            };
            return cli_manager::preview(&wish, actor, json);
        }
        ModCommand::Try {
            dir,
            give,
            power,
            talk,
            picks,
            quests,
            script,
            on,
            module,
            menus,
            start,
            in_profile,
            window,
            out,
            json,
            actor,
        } => {
            let wish = crate::mod_try::TryWish {
                dir,
                trial: crate::mod_trial::TrialWish {
                    give,
                    power,
                    talk,
                    picks,
                    quests,
                    script,
                    on,
                    module,
                    menus,
                    start,
                },
                in_profile,
                window: match window {
                    true => crate::mod_try::Window::UntilClosed,
                    false => crate::mod_try::Window::None,
                },
                mcp: false,
                out,
            };
            return cli_manager::try_mod(&wish, actor, json);
        }
        ModCommand::Check {
            path,
            format,
            json,
            strict,
        } => {
            let effective = if json { OutputFormat::Json } else { format };
            let path = cli_manager::check_target(&path);
            let paths = cli_manager::kjk_paths().ok();
            let discovery = kjk_game::discover();
            let may_build = cli_manager::may_build(paths.as_ref());
            let among = Among {
                paths: paths.as_ref(),
                may_build: &may_build,
                rooms: true,
            };
            let time = cli_manager::check_time();
            let check = || exec_check_among(&path, effective, strict, &discovery, &among);
            let (code, text) = time.during(check);
            told.1 = &CHECK_TEXT;
            (code, effective == OutputFormat::Json, text)
        }
        ModCommand::Build {
            dir,
            format,
            json,
            actor,
        } => {
            let effective = if json { OutputFormat::Json } else { format };
            let dir = match cli_manager::work_paths(actor.clone(), &dir, None) {
                Ok((dir, _)) => dir,
                Err(error) => {
                    return cli_manager::refused(effective == OutputFormat::Json, actor, error);
                }
            };
            let (code, text) = crate::cli_mod_pkg::exec_build(&dir, effective);
            told = (actor, &WORK_TEXT);
            (code, effective == OutputFormat::Json, text)
        }
        ModCommand::Drive {
            dir,
            vehicle,
            msec,
            format,
            json,
        } => {
            let json = json || format == OutputFormat::Json;
            told.1 = &["vehicles"];
            let driven = crate::cli_mod_drive::run(dir.as_deref(), vehicle.as_deref(), msec, json);
            tried(driven, json)
        }
        ModCommand::Fight {
            dir,
            fight,
            runs,
            seconds,
            format,
            json,
        } => {
            let json = json || format == OutputFormat::Json;
            told.1 = &["fights"];
            let fought = crate::cli_mod_fight::run(&dir, fight.as_deref(), runs, seconds, json);
            tried(fought, json)
        }
        ModCommand::Audit(args) => return crate::cli_mod_audit::run(&args, profile),
        ModCommand::Schemas { dir, json } => {
            if let Err(error) = cli_manager::may_write() {
                return cli_manager::refused(json, None, error);
            }
            let dir = cli_manager::check_target(&dir);
            tried(crate::cli_mod_records::write_schemas(&dir, json), json)
        }
        ModCommand::Bench {
            path,
            ticks,
            runs,
            rewind,
            actors,
            format,
            json,
        } => {
            let effective = if json { OutputFormat::Json } else { format };
            let (code, text) = exec_bench(path.as_deref(), ticks, runs, rewind, actors, effective);
            (code, effective == OutputFormat::Json, text)
        }
        ModCommand::LegacyParity {
            source,
            against,
            only_source,
            format,
            json,
        } => {
            let effective = if json { OutputFormat::Json } else { format };
            let (code, text) = exec_legacy_parity(&source, &against, only_source, effective);
            (code, effective == OutputFormat::Json, text)
        }
        ModCommand::Test {
            path,
            verify_stateless,
            verify_determinism,
            verify_rollback,
            verify_view,
            format,
            json,
        } => {
            let effective = if json { OutputFormat::Json } else { format };
            let (code, text) = crate::cli_mod_pkg::exec_test(
                &path,
                verify_stateless,
                verify_determinism,
                verify_rollback,
                verify_view,
                effective,
            );
            (code, effective == OutputFormat::Json, text)
        }
        ModCommand::Keygen { out, format, json } => {
            let effective = if json { OutputFormat::Json } else { format };
            if let Err(error) = cli_manager::may_write() {
                return cli_manager::refused(effective == OutputFormat::Json, None, error);
            }
            let (code, text) = crate::cli_mod_pkg::exec_keygen(&out, effective);
            (code, effective == OutputFormat::Json, text)
        }
        ModCommand::Pack {
            dir,
            out,
            compression,
            key,
            format,
            json,
            actor,
        } => {
            let effective = if json { OutputFormat::Json } else { format };
            let paths = cli_manager::work_paths(actor.clone(), &dir, Some(out.as_deref()));
            let (dir, out) = match paths {
                Ok(paths) => paths,
                Err(error) => {
                    return cli_manager::refused(effective == OutputFormat::Json, actor, error);
                }
            };
            let (code, text) = crate::cli_mod_pkg::exec_pack(
                &dir,
                out.as_deref(),
                compression,
                key.as_deref(),
                effective,
            );
            told = (actor, &WORK_TEXT);
            (code, effective == OutputFormat::Json, text)
        }
        ModCommand::Sign {
            archive,
            key,
            out,
            format,
            json,
        } => {
            let effective = if json { OutputFormat::Json } else { format };
            if let Err(error) = cli_manager::may_write() {
                return cli_manager::refused(effective == OutputFormat::Json, None, error);
            }
            let (code, text) =
                crate::cli_mod_pkg::exec_sign(&archive, &key, out.as_deref(), effective);
            (code, effective == OutputFormat::Json, text)
        }
        ModCommand::Verify {
            archive,
            trust_ring,
            trusted_keys,
            trust_tofu,
            format,
            json,
        } => {
            let effective = if json { OutputFormat::Json } else { format };
            let (code, text) = crate::cli_mod_pkg::exec_verify(
                &archive,
                trust_ring.as_deref(),
                trusted_keys.as_deref(),
                trust_tofu,
                effective,
            );
            (code, effective == OutputFormat::Json, text)
        }
    };

    let format = match is_json {
        true => OutputFormat::Json,
        false => OutputFormat::Text,
    };
    let (actor, quoting) = told;
    let output = cli_manager::report(actor, (&output, format), quoting);
    if is_json || code == ExitCode::SUCCESS {
        outln!("{output}");
    } else {
        eprintln!("{output}");
    }
    code
}

/// The exit code and the text of a command with the answer `done`. With `json`
/// the text of an error is JSON too.
fn tried(done: Result<String, String>, json: bool) -> (ExitCode, bool, String) {
    match done {
        Ok(text) => (ExitCode::SUCCESS, json, text),
        Err(why) if json => {
            let hint = "correct what the error names. kjk mod check names the mistakes in the files of a mod";
            let report = mod_reports::failed(ErrorCode::BadRequest, &why, hint);
            (ExitCode::from(2), true, report.to_string())
        }
        Err(why) => (ExitCode::from(2), false, why),
    }
}

/// Makes a mod from a template in `dir`, without a look at the games and
/// without a git repository. The numbers of a new item's model can then be the
/// same as those of another mod.
pub fn exec_new(
    dir: &Path,
    template: ModTemplate,
    game: &str,
    id: Option<&str>,
    name: Option<&str>,
) -> (ExitCode, String) {
    let new = NewMod {
        dir,
        template,
        kind: None,
        game,
        id,
        name,
        author: None,
        git: false,
    };
    match mod_templates::make(&new, &|_, _| Default::default()) {
        Ok(made) => (ExitCode::SUCCESS, made.said()),
        Err(why) => (ExitCode::from(2), why),
    }
}

/// Checks a mod folder, its `mod.toml`, or the `.toml` file of a profile.
pub fn exec_check(path: &Path, format: OutputFormat, strict: bool) -> (ExitCode, String) {
    let discovery = kjk_game::discover();
    exec_check_with_discovery(path, format, strict, &discovery)
}

/// Like [`exec_check`], using an explicit [`vfs::Discovery`] to locate the
/// game installs that the mods are checked against.
pub fn exec_check_with_discovery(
    path: &Path,
    format: OutputFormat,
    strict: bool,
    discovery: &vfs::Discovery,
) -> (ExitCode, String) {
    let among = Among {
        paths: None,
        may_build: &crate::cli_mod_wasm::always,
        rooms: true,
    };
    exec_check_among(path, format, strict, discovery, &among)
}

/// The folder of the file `path`. A name alone is a file in the current folder.
fn folder_of(path: &Path) -> &Path {
    let folder = path.parent();
    let folder = folder.filter(|folder| !folder.as_os_str().is_empty());
    folder.unwrap_or_else(|| Path::new("."))
}

/// What else a check looks at, and what it may do.
pub struct Among<'a> {
    /// The mod manager's folders, whose other mods can get in the way of the
    /// mod.
    pub paths: Option<&'a mod_manager::Paths>,
    /// Whether the check may build the Rust crate of a mod whose module is not
    /// there.
    pub may_build: crate::cli_mod_wasm::MayBuild<'a>,
    /// Whether the check looks for copied rooms of the game in a mod that
    /// others may share.
    pub rooms: bool,
}

/// Like [`exec_check_with_discovery`], with what `among` says.
pub fn exec_check_among(
    path: &Path,
    format: OutputFormat,
    strict: bool,
    discovery: &vfs::Discovery,
    among: &Among,
) -> (ExitCode, String) {
    if !path.exists() {
        return check_error(
            path,
            "unknown",
            format,
            &format!("The path {} does not exist.", path.display()),
        );
    }

    let is_mod_toml = path.is_file()
        && path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("mod.toml"));

    if path.is_dir() || is_mod_toml {
        let mod_dir = if is_mod_toml { folder_of(path) } else { path };
        if let Err(err) = mod_within_limits(mod_dir) {
            return check_error(path, "mod", format, &err);
        }
        let checked = check_single_mod(path, mod_dir, format, strict, discovery, among);
        in_time(checked, path, "mod", format)
    } else {
        let over = profile_over_limits(path);
        if !over.is_empty() {
            let err = profile_broken(path, &over).said().expect("a reason");
            return check_error(path, "profile", format, &err);
        }
        let checked = check_profile(path, format, strict, discovery, among.may_build);
        in_time(checked, path, "profile", format)
    }
}

/// The files that kjk cannot read, one line for each mistake.
#[derive(Default)]
struct Broken {
    lines: Vec<String>,
    /// The ID of the mod whose files kjk reads now, when it reads more than
    /// one mod. A line that does not start with the ID gets it.
    of: Option<String>,
}

impl Broken {
    /// The value of `read`. In the place of an error it returns the default
    /// value, and keeps the lines of the error that it does not have yet.
    fn keep<T: Default>(&mut self, read: Result<T, String>) -> T {
        read.unwrap_or_else(|error| {
            let error = mod_reports::one_line_each(&error);
            for line in error.lines().filter(|line| !line.trim().is_empty()) {
                if self.lines.iter().any(|kept| kept.ends_with(line)) {
                    continue;
                }
                self.lines.push(match &self.of {
                    Some(id)
                        if !line.starts_with(id) && !line.starts_with(&format!("mod {id}")) =>
                    {
                        format!("{id}: {line}")
                    }
                    _ => line.to_string(),
                });
            }
            T::default()
        })
    }

    fn said(&self) -> Option<String> {
        (!self.lines.is_empty()).then(|| self.lines.join("\n"))
    }
}

/// What the files of some mods say. The checks after the reading compare it, so
/// that kjk reads these files once. Only the check of the links between levels
/// reads the level files again.
#[derive(Default)]
struct ModFiles {
    /// What [`crate::mod_checks::assets_checked`] returns.
    indices: Vec<Option<DirIndex>>,
    /// The level files of each mod.
    level: Vec<level_data::LevelSummary>,
    /// The record files by their paths in `records/`.
    record_files: Vec<String>,
    /// Every record patch with the ID of its mod, in load order.
    patches: Vec<(String, RecordPatch)>,
    powers: Vec<PowerShape>,
    styles: Vec<SaberStyle>,
    texts: Vec<record::TextLine>,
    ui_layouts: usize,
    /// The warnings about `powers/`, `styles/` and `ui/`, for the checks of
    /// them.
    power_warnings: Vec<String>,
    style_warnings: Vec<String>,
    ui_warnings: Vec<String>,
}

impl ModFiles {
    /// Reads the files of `mods`, each a manifest and its folder or its packed
    /// file, in load order. `broken` gets every file that kjk cannot read.
    fn read(
        mods: &[(&ModManifest, &Path)],
        warnings: &mut Vec<String>,
        broken: &mut Broken,
    ) -> ModFiles {
        let mut files = ModFiles::default();
        for (manifest, dir) in mods {
            broken.of = (mods.len() > 1).then(|| manifest.id.clone());
            match record::ModSource::open(dir) {
                Ok(source) => files.read_mod(manifest, &source, broken),
                Err(error) => broken.keep(Err(error)),
            }
        }
        broken.of = None;
        files.indices = broken.keep(crate::mod_checks::assets_checked(mods, warnings));
        files.ui_layouts = ui_read(mods, &mut files.ui_warnings, broken);
        files
    }

    fn read_mod(
        &mut self,
        manifest: &ModManifest,
        source: &record::ModSource,
        broken: &mut Broken,
    ) {
        let id = &manifest.id;
        let of_ja = manifest.game == Game::JediAcademy;
        (self.level).push(broken.keep(record::check_level_files(manifest, source)));

        let records = broken.keep(source.names("records", ".rec.toml", true));
        if of_ja && !records.is_empty() {
            broken.keep::<()>(Err("Jedi Academy (`ja`) mods do not support `records/*.rec.toml` patches; only `rules/*.toml` overlays are supported".to_string()));
        } else {
            let patches = source.parsed("records", ".rec.toml", true, |rel, text| {
                patches_of(manifest, &format!("{id}/{rel}"), text)
            });
            let patches = broken.keep(patches).into_iter().flatten();
            (self.patches).extend(patches.map(|patch| (id.clone(), patch)));
        }
        (self.record_files).extend(without_folder(&records));

        let powers = broken.keep(source.names("powers", ".toml", false));
        let claimed = manifest.capabilities.powers;
        (self.power_warnings).extend(capability_mismatch(id, "powers", claimed, &powers));
        (self.powers).extend(broken.keep(record::mod_power_shapes_in(source, id)));

        let styles = broken.keep(source.names("styles", ".toml", false));
        let claimed = manifest.capabilities.styles;
        (self.style_warnings).extend(capability_mismatch(id, "styles", claimed, &styles));
        let read = styles_allowed(manifest, &styles);
        (self.styles)
            .extend(broken.keep(read.and_then(|()| record::mod_saber_styles_in(source, id))));

        let texts = broken.keep(source.names("text", ".toml", false));
        let read = match of_ja && !texts.is_empty() {
            true => Err(format!(
                "{id}: Jedi Academy (`ja`) mods cannot add talk-table lines, so `text/*.toml` files are refused"
            )),
            false => record::mod_text_lines_in(source, id),
        };
        (self.texts).extend(broken.keep(read));
    }

    /// The `spells.2da` labels that the records add or change.
    fn spells(&self) -> BTreeSet<String> {
        (self.patches.iter())
            .filter_map(|(_, patch)| spells_label(&patch.record))
            .collect()
    }
}

/// The files `files` of a mod by their paths in the mod's folder that has them.
fn without_folder(files: &[String]) -> impl Iterator<Item = String> + '_ {
    (files.iter()).map(|rel| {
        rel.split_once('/')
            .map_or(rel.as_str(), |(_, rest)| rest)
            .into()
    })
}

/// The patches of the record file `display` with the text `text`. A patch for
/// another game than the mod's and a value that the game cannot use are errors.
fn patches_of(
    manifest: &ModManifest,
    display: &str,
    text: &str,
) -> Result<Vec<RecordPatch>, String> {
    let patches = record::parse_record_toml(text, display)?;
    level_data::every(patches.iter().map(|patch| {
        match patch.record.game().filter(|game| *game != manifest.game) {
            None => validate_patch_offline(patch),
            Some(game) => Err(format!(
                "{display}: record {} targets game {}, expected {}",
                patch.record,
                game.key(),
                manifest.game.key()
            )),
        }
    }))?;
    Ok(patches)
}

/// Checks the files of the mod at `root` before anything reads them, and the
/// links in its `.kjk-studio/` folder ([`record::limits`]).
fn mod_within_limits(root: &Path) -> Result<(), String> {
    record::limits::check_files(root)?;
    record::limits::studio_links_checked(root)
}

/// The mods that are on in the profile `path` and whose files kjk must not read
/// ([`mod_within_limits`]), each by its folder or its packed file, with the
/// reason. A profile that kjk cannot read has none, because [`check_profile`]
/// says what is wrong with it. A mod that is not there and a folder that has
/// only files of the game are not in the list either.
fn profile_over_limits(path: &Path) -> BTreeMap<PathBuf, String> {
    let Ok(profile) = Profile::from_file(path) else {
        return BTreeMap::new();
    };
    let base = path.parent().unwrap_or_else(|| Path::new("."));
    (profile.layers.iter())
        .filter(|layer| layer.enabled)
        .filter_map(|layer| Some((layer, resolve_profile_path(base, layer.path.as_deref()?))))
        .filter(|(layer, root)| match layer.kind {
            LayerKind::ModFolder => root.join("mod.toml").is_file(),
            LayerKind::KjkMod => root.is_file(),
            _ => false,
        })
        .filter_map(|(_, root)| {
            let why = mod_within_limits(&root).err()?;
            Some((root, why))
        })
        .collect()
}

/// The report `checked`, or the answer that the check left files out, when its
/// time ended before it looked at every file ([`CheckTime`]).
fn in_time(
    checked: (ExitCode, String),
    path: &Path,
    kind: &str,
    format: OutputFormat,
) -> (ExitCode, String) {
    let left = CheckTime::now().left_out();
    if left.is_empty() {
        return checked;
    }
    let report = mod_reports::not_whole(path, kind, &left);
    let out = match format {
        OutputFormat::Json => report.to_string(),
        OutputFormat::Text => mod_reports::not_whole_text(&report),
    };
    (ExitCode::from(2), out)
}

fn check_single_mod(
    display_path: &Path,
    mod_dir: &Path,
    format: OutputFormat,
    strict: bool,
    discovery: &vfs::Discovery,
    among: &Among,
) -> (ExitCode, String) {
    let manifest_path = mod_dir.join("mod.toml");
    let manifest = match ModManifest::from_file(&manifest_path) {
        Ok(m) => m,
        Err(err) => return check_error(display_path, "mod", format, &err),
    };
    let source = record::ModSource::Dir(mod_dir.to_path_buf());
    let mods = [(&manifest, mod_dir)];
    let mut broken = Broken::default();
    let mut warnings = Vec::new();
    let mut book = RuleBook::defaults();
    let rules = apply_rule_files(&source, mod_dir, Some(&manifest.id), &mut book);
    let (rule_files, rule_changes) = broken.keep(rules);
    let rule_files: Vec<String> = without_folder(&rule_files).collect();
    let files = ModFiles::read(&mods, &mut warnings, &mut broken);
    if let Some(err) = broken.said() {
        return check_error(display_path, "mod", format, &err);
    }
    let level = &files.level[0];
    if level.files > 0
        && let Err(err) = area_links_checked(&mods, &mut warnings)
    {
        return check_error(display_path, "mod", format, &err);
    }

    let spell_labels = files.spells();
    let unseen = |_: &str| Defined::Unseen;
    if let Err(err) = powers_checked(manifest.game, &files, &spell_labels, &unseen, &mut warnings) {
        return check_error(display_path, "mod", format, &err);
    }
    styles_checked(&files, &mut warnings);
    let may_build = among.may_build;
    let hooks = crate::cli_mod_wasm::mods_checked(&mods, &book, may_build, &mut warnings);
    let wasm_hooks = match hooks {
        Ok(hooks) => hooks,
        Err(err) => return check_error(display_path, "mod", format, &err),
    };
    let script_hooks = match crate::cli_mod_wasm::scripts_checked(&mods, &mut warnings) {
        Ok(hooks) => hooks,
        Err(err) => return check_error(display_path, "mod", format, &err),
    };
    let is_whole = manifest.requires_mods.is_empty()
        && (manifest.requires_interfaces.iter()).all(|of| record::is_engine_interface(of));
    let campaigns = crate::cli_mod_wasm::campaigns_checked(&mods, &book, is_whole, &mut warnings);
    if let Err(err) = campaigns {
        return check_error(display_path, "mod", format, &err);
    }
    let view_wasm_modules =
        match crate::cli_mod_wasm::view_mods_checked(&mods, false, may_build, &mut warnings) {
            Ok(modules) => modules,
            Err(err) => return check_error(display_path, "mod", format, &err),
        };
    warnings.extend(files.ui_warnings.iter().cloned());
    warnings.extend(session::mod_hooks::component_warnings(&manifest));
    warnings.extend(record::engine::leaving(&manifest.requires_interfaces));
    if manifest.needs_one_area() {
        warnings.push(format!(
            "{}: the mod does not say that its code works when several areas are active at once, so a game or a server with several active areas refuses it. Write `multi_cell = true` under `[streaming]` when it does",
            manifest.id
        ));
    }
    if let Err(err) = inputs_checked(&mods, &spell_labels, &unseen) {
        return check_error(display_path, "mod", format, &err);
    }
    let (text_count, foreign_text) = match text_checked(&files, true) {
        Ok((count, found)) => {
            let foreign = !found.is_empty();
            warnings.extend(found);
            (count, foreign)
        }
        Err(err) => return check_error(display_path, "mod", format, &err),
    };
    let named = match crate::cli_mod_records::files(&mods) {
        Ok(named) => named,
        Err(err) => return check_error(display_path, "mod", format, &err),
    };
    let solved = [record::SolvedMod {
        manifest: manifest.clone(),
        root: mod_dir.to_path_buf(),
        profile_index: None,
    }];
    let plugins = match crate::cli_mod_records::plugins(&solved, &book) {
        Ok(plugins) => plugins,
        Err(err) => return check_error(display_path, "mod", format, &err),
    };
    let own = (&solved[..], &plugins);
    match crate::cli_mod_records::check(manifest.game, &files.patches, named, own, &book) {
        Ok(found) => warnings.extend(found),
        // A mod can change the records of another mod, and that one is not here
        // now.
        Err(found) if !manifest.requires_mods.is_empty() => warnings.push(format!(
            "the vehicles and the star systems were checked without the mods that this mod needs. Check the profile to check them together. Found now: {found}"
        )),
        Err(err) => return check_error(display_path, "mod", format, &err),
    }
    let profile = clean_profile(manifest.game, &manifest.id, &[(&manifest.id, mod_dir)]);
    // A mod that names another mod's text lines loads only with that mod,
    // so its scripts are compiled when the profile is checked.
    let scripts = match foreign_text {
        true => Ok(ScriptCheck::skipped(
            "the mod names text lines of another mod. Check the profile to compile them",
        )),
        false => scripts_checked(&profile, None, &solved, &files.patches, discovery),
    };
    let scripts = match scripts {
        Ok(scripts) => {
            warnings.extend(scripts.warnings.iter().cloned());
            scripts
        }
        Err(err) => return check_error(display_path, "mod", format, &err),
    };
    let checked = crate::mod_checks::Checked {
        manifest: &manifest,
        dir: mod_dir,
        index: files.indices[0].as_ref(),
        patches: &files.patches,
    };
    let taken =
        || crate::model_numbers::Taken::read(discovery, among.paths, manifest.game, &manifest.id);
    let not_checked =
        crate::mod_checks::content_checked(&checked, discovery, &taken, &mut warnings);

    if let Some(paths) = among.paths {
        warnings.extend(mod_manager::patch::unfitting_in_profiles(paths, mod_dir));
    }
    if manifest.capabilities.rules && rule_files.is_empty() {
        warnings.push("`capabilities.rules = true` but no `rules/*.toml` files found".to_string());
    }
    if manifest.capabilities.records && files.record_files.is_empty() {
        warnings.push(
            "`capabilities.records = true` but no `records/*.rec.toml` files found".to_string(),
        );
    }
    if !manifest.capabilities.assets && mod_dir.join("override").is_dir() {
        warnings.push(
            "`capabilities.assets = false` but the mod has an `override` folder, whose files the game reads".to_string(),
        );
    }

    let stock = if matches!(manifest.game, Game::Kotor1 | Game::Kotor2) {
        discovery
            .get(manifest.game)
            .and_then(|found| vfs::DirIndex::of_install(found).ok())
            .map(|index| vfs::resolver::StockTxiLookup::from_index(manifest.game, &index))
    } else {
        None
    };
    if stock.is_none()
        && matches!(manifest.game, Game::Kotor1 | Game::Kotor2)
        && record::mod_has_txi_or_tpc_files(&manifest, mod_dir)
    {
        warnings.push(format!(
            "no {} install was found, so .txi and .tpc textures could not be compared against stock layers. Any additive texture is conservatively labelled sim-affecting, and a .txi that removes a stock additive flag cannot be detected without an install",
            manifest.game.key()
        ));
    }

    let ja_check = match ja_assets_checked(&[(&manifest, mod_dir)], discovery) {
        Ok(check) => check,
        Err(err) => return check_error(display_path, "mod", format, &err),
    };
    let map_check = match maps_and_cuts_checked(
        manifest.game,
        &[(&manifest, mod_dir)],
        true,
        discovery,
        &mut warnings,
    ) {
        Ok(check) => check,
        Err(err) => return check_error(display_path, "mod", format, &err),
    };
    let installs = InstallChecks {
        scripts: &scripts,
        ja: &ja_check,
        rooms: &map_check,
    };
    let mut skipped_checks = installs.skipped(manifest.game.key());
    skipped_checks.extend(not_checked.map(str::to_string));

    let sharing = crate::mod_sharing::checked(&manifest, mod_dir, discovery, among.rooms);
    warnings.extend(sharing.warnings);
    skipped_checks.extend(sharing.skipped.clone());

    let mut errors = crate::cli_mod_wasm::missing(&mods, may_build);
    errors.extend(crate::cli_mod_wasm::left_out(&manifest, mod_dir));
    errors.extend(record::validate_mod_version(&manifest.version).err());
    errors.extend(sharing.errors);
    let ok = errors.is_empty() && (!strict || warnings.is_empty());
    let code = if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    };

    let sim_impact = record::classify_mod_sim_impact_with_stock(
        &manifest,
        mod_dir,
        None,
        files.indices[0].as_ref(),
        stock.as_ref(),
    );
    let changes = match sim_impact {
        record::ModSimImpact::SimAffecting => "affects saves and co-op",
        record::ModSimImpact::ClientOnly => "graphics and sound only",
    };

    let out = match format {
        OutputFormat::Json => mod_reports::checked(json!({
            "status": if ok { "ok" } else { "error" },
            "kind": "mod",
            "path": display_path.to_string_lossy(),
            "id": manifest.id,
            "name": manifest.name,
            "version": manifest.version,
            "game": manifest.game.key(),
            "tier": manifest.tier,
            "engine_api": manifest.engine_api,
            "sim_impact": sim_impact,
            "rule_files": rule_files,
            "rule_overrides": rule_changes,
            "record_files": files.record_files,
            "record_patches": files.patches.len(),
            "power_shapes": files.powers.len(),
            "saber_styles": files.styles.len(),
            "wasm_hooks": wasm_hooks,
            "script_hooks": script_hooks,
            "view_wasm_modules": view_wasm_modules,
            "ui_layouts": files.ui_layouts,
            "text_lines": text_count,
            "level_files": level.files,
            "level_capabilities": level.needs.iter().map(|need| need.key()).collect::<Vec<_>>(),
            "ja_assets_checked": ja_check.checked,
            "kotor_map_rooms_checked": map_check.kotor_checked,
            "skipped_checks": skipped_checks,
            "scripts_compiled": scripts.compiled,
            "warnings": warnings,
            "diagnostics": sharing.diagnostics,
            "notes": sharing.notes,
            "error": error_of(&errors),
        }))
        .to_string(),
        OutputFormat::Text => {
            let (id, version) = (&manifest.id, &manifest.version);
            let what = format!("{id} v{version} ({}, {changes})", game_name(manifest.game));
            let found = [
                (rule_changes, "rule change"),
                (files.patches.len(), "record change"),
                (files.powers.len(), "Force power"),
                (files.styles.len(), "lightsaber style"),
                (wasm_hooks.len(), "WASM hook"),
                (script_hooks.len(), "script function"),
                (view_wasm_modules.len(), "view WASM module"),
                (files.ui_layouts, "menu layout"),
                (text_count, "text line"),
                (level.files, "level file"),
            ];
            let found = found.into_iter().chain(installs.counts());
            summary_line(ok, &what, found, warnings.len())
        }
    };
    if format == OutputFormat::Json {
        return (code, out);
    }
    let notes = sharing.notes.iter().map(|note| format!("note: {note}"));
    let found = (!warnings.is_empty()).then(|| warning_lines(&warnings));
    let more = (error_of(&errors).into_iter())
        .chain(found)
        .chain(notes)
        .chain(installs.notes(manifest.game))
        .chain(not_checked.map(str::to_string))
        .chain(sharing.skipped);
    let lines: Vec<String> = std::iter::once(out).chain(more).collect();
    (code, lines.join("\n"))
}

/// The `spells.2da` label that `record` adds or changes, if it is a row of
/// that table.
fn spells_label(record: &RecordId) -> Option<String> {
    match record {
        RecordId::TwoDa { table, label, .. } if table.eq_ignore_ascii_case("spells") => {
            Some(label.to_ascii_uppercase())
        }
        _ => None,
    }
}

/// The errors `errors` of a check that went on to its end, as one text.
fn error_of(errors: &[String]) -> Option<String> {
    (!errors.is_empty()).then(|| mod_reports::one_line_each(&errors.join("\n")))
}

/// One line for each warning, for the text output.
fn warning_lines(warnings: &[String]) -> String {
    let lines: Vec<String> = warnings
        .iter()
        .map(|warning| format!("warning: {warning}"))
        .collect();
    lines.join("\n")
}

/// Checks the power shapes (`powers/*.toml`) of `files` for the game `game`.
/// `defined` holds the `spells.2da` labels the mods' records define, in upper
/// case. `table` says whether a label no record defines is a row of the
/// profile's `spells.2da` (`mod_powers::Defined`). A level outside 1 to 3 is
/// refused when the file is read, and `sim::combat::mod_powers::check` judges
/// the rest.
fn powers_checked(
    game: Game,
    files: &ModFiles,
    defined: &BTreeSet<String>,
    table: &dyn Fn(&str) -> Defined,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    let entries: Vec<Declared> = (files.powers.iter())
        .map(|shape| Declared {
            by: &shape.by,
            label: &shape.row,
            shape: &shape.shape,
            level: shape.level,
        })
        .collect();
    let defined = |label: &str| match defined.contains(label) {
        true => Defined::Yes,
        false => table(label),
    };
    warnings.extend(files.power_warnings.iter().cloned());
    warnings.extend(mod_powers::check(
        game == Game::JediAcademy,
        &entries,
        &defined,
    )?);
    Ok(())
}

/// Whether `label` is a row of the `spells.2da` that the profile `loaded`
/// serves, with its patcher layers applied. The game's install is opened
/// the first time a label asks. Without the install the row is
/// `Defined::Unseen`.
fn profile_table(loaded: &LoadedProfile) -> impl Fn(&str) -> Defined + '_ {
    let labels: std::cell::OnceCell<Option<BTreeSet<String>>> = std::cell::OnceCell::new();
    move |label: &str| {
        let labels = labels.get_or_init(|| {
            let discovery = kjk_game::discover();
            let install = kjk_game::installs::open_with_profile(
                &discovery,
                loaded.profile.game,
                loaded,
                None,
            )
            .ok()?;
            let spells = install.base().ok()?.two_da("spells")?;
            let rows = 0..spells.cells.len();
            Some(
                rows.filter_map(|at| spells.text(at, "label"))
                    .map(|label| label.to_ascii_uppercase())
                    .collect(),
            )
        });
        match labels {
            Some(labels) if labels.contains(label) => Defined::Yes,
            Some(_) => Defined::No,
            None => Defined::Unseen,
        }
    }
}

/// The warning for a mod `id` whose capability `name` (`claimed`) does not
/// match whether it has `name/*.toml` files (`files`), if they differ.
fn capability_mismatch(id: &str, name: &str, claimed: bool, files: &[String]) -> Option<String> {
    match (claimed, files.is_empty()) {
        (true, true) => Some(format!(
            "{id}: `capabilities.{name} = true` but no `{name}/*.toml` files found"
        )),
        (false, false) => Some(format!(
            "{id}: `{name}/*.toml` files found but `capabilities.{name}` is not true"
        )),
        _ => None,
    }
}

/// Checks the lightsaber styles (`styles/*.toml`) of `files`. Two declarations
/// of one style ID are a warning: the later mod in the load order wins. Where
/// this machine has Movie Duels' skeletons (`stance_sets::offered_folders`), a
/// skeleton that names none of them is a warning, because the style then takes
/// effect for no character. Without Movie Duels the skeleton is not checked.
fn styles_checked(files: &ModFiles, warnings: &mut Vec<String>) {
    let styles = &files.styles;
    warnings.extend(files.style_warnings.iter().cloned());
    let offered = match styles.is_empty() {
        true => Vec::new(),
        false => kjk_game::stance_sets::offered_folders(&crate::discover()).unwrap_or(Vec::new()),
    };
    for (at, style) in styles.iter().enumerate() {
        let skeleton = style.skeleton.as_str();
        let known = offered
            .iter()
            .any(|folder| folder.eq_ignore_ascii_case(skeleton));
        if !offered.is_empty() && !known {
            warnings.push(format!(
                "{}: style `{}`: the skeleton `{skeleton}` is not one of the Movie Duels skeletons on this machine, so no character takes the style here",
                style.by, style.id
            ));
        }
        if let Some(later) = styles[at + 1..].iter().find(|later| later.id == style.id) {
            warnings.push(format!(
                "style `{}` is declared by {} and by {}. The later declaration, by {}, wins",
                style.id, style.by, later.by, later.by
            ));
        }
    }
}

/// The files that kjk cannot read of the mods that are on in the profile
/// `path`. The game stops at the first broken file of a profile, or it leaves a
/// mod out, so this reads the mods without it. It does not read the mods in
/// `over` ([`profile_over_limits`]), and only says what is wrong with them.
fn profile_broken(path: &Path, over: &BTreeMap<PathBuf, String>) -> Broken {
    let mut broken = Broken::default();
    // The game says what is wrong with the profile itself.
    let Ok(profile) = Profile::from_file(path) else {
        return broken;
    };
    let base = path.parent().unwrap_or(Path::new(""));
    let mut book = RuleBook::defaults();
    let mut read: Vec<(ModManifest, PathBuf)> = Vec::new();
    for layer in profile.layers.iter().filter(|layer| layer.enabled) {
        let Some(rel) = &layer.path else {
            continue;
        };
        let root = resolve_profile_path(base, rel);
        let there = match layer.kind {
            LayerKind::ModFolder | LayerKind::TslPatch => root.is_dir(),
            LayerKind::KjkMod => root.is_file(),
            _ => continue,
        };
        if !there {
            broken.keep::<()>(Err(PausedLayer::missing(&layer.name).message));
            continue;
        }
        if let Some(why) = over.get(&root) {
            broken.keep::<()>(Err(format!("{}: {why}", layer.name)));
            continue;
        }
        // A folder without a mod.toml has rules too. A TSLPatcher mod has none.
        let mod_toml = root.join("mod.toml");
        let opened = match layer.kind {
            LayerKind::TslPatch => continue,
            LayerKind::ModFolder if !mod_toml.is_file() => {
                Ok((record::ModSource::Dir(root.clone()), None))
            }
            LayerKind::ModFolder => ModManifest::from_file(&mod_toml)
                .map(|manifest| (record::ModSource::Dir(root.clone()), Some(manifest))),
            _ => record::ModSource::open(&root)
                .and_then(|source| Ok((source.clone(), Some(source.manifest()?)))),
        };
        let (source, manifest) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                let paused = PausedLayer::unreadable(&layer.name, &error);
                broken.keep::<()>(Err(paused.message));
                continue;
            }
        };
        let owner = manifest.as_ref().map(|manifest| manifest.id.as_str());
        broken.keep(apply_rule_files(&source, &root, owner, &mut book));
        read.extend(manifest.map(|manifest| (manifest, root)));
    }
    let mods: Vec<(&ModManifest, &Path)> = (read.iter())
        .map(|(manifest, root)| (manifest, root.as_path()))
        .collect();
    ModFiles::read(&mods, &mut Vec::new(), &mut broken);
    broken
}

fn check_profile(
    path: &Path,
    format: OutputFormat,
    strict: bool,
    discovery: &vfs::Discovery,
    may_build: crate::cli_mod_wasm::MayBuild,
) -> (ExitCode, String) {
    // The game starts without a paused mod, so a profile with one fails the
    // check.
    let loaded = match LoadedProfile::from_file(path) {
        Ok(loaded) if loaded.paused.is_empty() => loaded,
        other => {
            let mut broken = profile_broken(path, &BTreeMap::new());
            match other {
                Ok(loaded) => {
                    for pause in loaded.paused {
                        broken.keep::<()>(Err(pause.message));
                    }
                }
                Err(err) => broken.keep(Err(err)),
            }
            let err = broken.said().expect("a reason");
            return check_error(path, "profile", format, &err);
        }
    };

    for layer in &loaded.profile.layers {
        if !layer.enabled {
            continue;
        }
        if matches!(layer.kind, LayerKind::ModFolder | LayerKind::TslPatch) {
            let Some(rel) = &layer.path else {
                return check_error(
                    path,
                    "profile",
                    format,
                    &format!(
                        "{} layer {:?} is missing `path`",
                        layer.kind.as_str(),
                        layer.name
                    ),
                );
            };
            let dir = resolve_profile_path(&loaded.base_dir, rel);
            if !dir.is_dir() {
                return check_error(
                    path,
                    "profile",
                    format,
                    &format!(
                        "virtual {} folder {:?} not found: {}",
                        layer.kind.as_str(),
                        layer.name,
                        dir.display()
                    ),
                );
            }
            if layer.kind == LayerKind::TslPatch {
                if loaded.profile.game == Game::JediAcademy {
                    return check_error(
                        path,
                        "profile",
                        format,
                        &format!(
                            "Jedi Academy (`ja`) profiles do not support `tsl_patch` layer {:?}",
                            layer.name
                        ),
                    );
                }
                match has_tsl_patch_payload(&dir) {
                    Ok(true) => {}
                    Ok(false) => {
                        return check_error(
                            path,
                            "profile",
                            format,
                            &format!(
                                "tsl_patch layer {:?} ({}) has no `tslpatchdata/` directory or `changes.ini`/`namespaces.ini`",
                                layer.name,
                                dir.display()
                            ),
                        );
                    }
                    Err(err) => return check_error(path, "profile", format, &err),
                }
            }
        }
    }

    let mods: Vec<(&ModManifest, &Path)> = loaded
        .solved_mods
        .iter()
        .map(|solved| (&solved.manifest, solved.root.as_path()))
        .collect();
    let mut warnings = Vec::new();
    let mut broken = Broken::default();
    let files = ModFiles::read(&mods, &mut warnings, &mut broken);
    if let Some(err) = broken.said() {
        return check_error(path, "profile", format, &err);
    }
    let game = loaded.profile.game;
    let (record_files_total, record_patches_total, conflicts) =
        match scan_static_conflicts(game, &loaded.solved_mods) {
            Ok(res) => res,
            Err(err) => return check_error(path, "profile", format, &err),
        };
    let defined = files.spells();
    let table = profile_table(&loaded);
    if let Err(err) = powers_checked(game, &files, &defined, &table, &mut warnings) {
        return check_error(path, "profile", format, &err);
    }
    styles_checked(&files, &mut warnings);
    let hooks = crate::cli_mod_wasm::mods_checked(&mods, &loaded.rules, may_build, &mut warnings);
    let wasm_hooks = match hooks {
        Ok(hooks) => hooks,
        Err(err) => return check_error(path, "profile", format, &err),
    };
    let script_hooks = match crate::cli_mod_wasm::scripts_checked(&mods, &mut warnings) {
        Ok(hooks) => hooks,
        Err(err) => return check_error(path, "profile", format, &err),
    };
    let campaigns =
        crate::cli_mod_wasm::campaigns_checked(&mods, &loaded.rules, true, &mut warnings);
    if let Err(err) = campaigns {
        return check_error(path, "profile", format, &err);
    }
    let view = crate::cli_mod_wasm::view_mods_checked(&mods, true, may_build, &mut warnings);
    let view_wasm_modules = match view {
        Ok(modules) => modules,
        Err(err) => return check_error(path, "profile", format, &err),
    };
    warnings.extend(files.ui_warnings.iter().cloned());
    if let Err(err) = inputs_checked(&mods, &defined, &table) {
        return check_error(path, "profile", format, &err);
    }
    let text_count = match text_checked(&files, false) {
        Ok((count, found)) => {
            warnings.extend(found);
            count
        }
        Err(err) => return check_error(path, "profile", format, &err),
    };
    let plugins = match crate::cli_mod_records::plugins(&loaded.solved_mods, &loaded.rules) {
        Ok(plugins) => plugins,
        Err(err) => return check_error(path, "profile", format, &err),
    };
    let named = crate::cli_mod_records::files(&mods);
    let own = (&loaded.solved_mods[..], &plugins);
    match named.and_then(|named| {
        crate::cli_mod_records::check(game, &files.patches, named, own, &loaded.rules)
    }) {
        Ok(found) => warnings.extend(found),
        Err(err) => return check_error(path, "profile", format, &err),
    }
    let scripts = match scripts_checked(
        &loaded.profile,
        Some(&loaded.base_dir),
        &loaded.solved_mods,
        &files.patches,
        discovery,
    ) {
        Ok(scripts) => {
            warnings.extend(scripts.warnings.iter().cloned());
            scripts
        }
        Err(err) => return check_error(path, "profile", format, &err),
    };
    let (level_files, level_changes) = match profile_level_files_checked(&mods) {
        Ok(res) => res,
        Err(err) => return check_error(path, "profile", format, &err),
    };
    if level_files > 0
        && let Err(err) = area_links_checked(&mods, &mut warnings)
    {
        return check_error(path, "profile", format, &err);
    }
    let ja_check = match ja_assets_checked(&mods, discovery) {
        Ok(check) => check,
        Err(err) => return check_error(path, "profile", format, &err),
    };
    let map_check = match maps_and_cuts_checked(game, &mods, false, discovery, &mut warnings) {
        Ok(check) => check,
        Err(err) => return check_error(path, "profile", format, &err),
    };
    let installs = InstallChecks {
        scripts: &scripts,
        ja: &ja_check,
        rooms: &map_check,
    };
    let skipped_checks = installs.skipped(game.key());

    let missing = crate::cli_mod_wasm::missing(&mods, may_build);
    let ok = missing.is_empty() && (!strict || (conflicts.is_empty() && warnings.is_empty()));
    let code = if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    };

    let solved_ids: Vec<&str> = loaded
        .solved_mods
        .iter()
        .map(|m| m.manifest.id.as_str())
        .collect();
    let out = match format {
        OutputFormat::Json => mod_reports::checked(json!({
            "status": if ok { "ok" } else { "error" },
            "kind": "profile",
            "path": path.to_string_lossy(),
            "name": loaded.profile.name,
            "game": loaded.profile.game.key(),
            "layers": loaded.profile.layers.len(),
            "solved_mods": solved_ids,
            "applied_rule_count": loaded.applied_rule_count,
            "record_files": record_files_total,
            "record_patches": record_patches_total,
            "conflicts": conflicts,
            "power_shapes": files.powers.len(),
            "saber_styles": files.styles.len(),
            "wasm_hooks": wasm_hooks,
            "script_hooks": script_hooks,
            "view_wasm_modules": view_wasm_modules,
            "ui_layouts": files.ui_layouts,
            "text_lines": text_count,
            "level_files": level_files,
            "level_changes": level_changes,
            "ja_assets_checked": ja_check.checked,
            "kotor_map_rooms_checked": map_check.kotor_checked,
            "skipped_checks": skipped_checks,
            "scripts_compiled": scripts.compiled,
            "warnings": warnings,
            "error": error_of(&missing),
            "edition": format!("{:016x}", loaded.rules.edition()),
        }))
        .to_string(),
        OutputFormat::Text => {
            let what = format!("the profile {} ({})", loaded.profile.name, game_name(game));
            let layers = loaded.profile.layers.iter();
            let found = [
                (
                    layers.filter(|layer| !layer.kind.is_foundation()).count(),
                    "mod",
                ),
                (loaded.applied_rule_count, "rule change"),
                (record_patches_total, "record change"),
                (conflicts.len(), "record conflict"),
                (files.powers.len(), "Force power"),
                (files.styles.len(), "lightsaber style"),
                (wasm_hooks.len(), "WASM hook"),
                (script_hooks.len(), "script function"),
                (view_wasm_modules.len(), "view WASM module"),
                (files.ui_layouts, "menu layout"),
                (text_count, "text line"),
                (level_files, "level file"),
                (level_changes.len(), "level replacement"),
            ];
            let found = found.into_iter().chain(installs.counts());
            summary_line(ok, &what, found, warnings.len())
        }
    };
    if format == OutputFormat::Json {
        return (code, out);
    }
    let found = (!warnings.is_empty()).then(|| warning_lines(&warnings));
    let more = (level_changes.iter().map(ToString::to_string))
        .chain(conflicts.iter().map(ToString::to_string))
        .chain(error_of(&missing))
        .chain(found)
        .chain(installs.notes(game));
    let lines: Vec<String> = std::iter::once(out).chain(more).collect();
    (code, lines.join("\n"))
}

/// Reads `ui/tokens.json` and the `ui/*.toml` layout files of `mods` (Phase
/// 3.5), and the screens of the mods in `ui/screens/*.toml`. The tokens of a
/// later mod replace those of an earlier one, and every layout has to fit the
/// tokens. Returns how many layouts and screens there are. `broken` gets every
/// file that kjk cannot use.
fn ui_read(
    mods: &[(&ModManifest, &Path)],
    warnings: &mut Vec<String>,
    broken: &mut Broken,
) -> usize {
    let mut tokens = ui::tokens::UiTokens::embedded().as_ref().clone();
    let mut owners = BTreeMap::new();
    let mut diags = Vec::new();
    // Each mod's source and every file under its `ui/` folder, read once
    // from a mod folder and a packed mod alike.
    let sources: Vec<_> = (mods.iter())
        .filter_map(|&(manifest, dir)| {
            let source = record::ModSource::open(dir).ok()?;
            let files = broken.keep(source.names("ui", "", true));
            Some((manifest, source, files))
        })
        .collect();
    let mut whole = true;
    for (manifest, source, files) in &sources {
        let tokens_file = files
            .iter()
            .find(|rel| rel.eq_ignore_ascii_case("ui/tokens.json"));
        let Some(rel) = tokens_file else {
            continue;
        };
        let read = (source.read_to_string(rel, MAX_ENTRY_UNCOMPRESSED as u64)).and_then(|json| {
            tokens.apply_override_json(&manifest.id, &json, &mut owners, &mut diags)
        });
        whole &= read.is_ok();
        let label = format!("{}/ui/tokens.json: ", manifest.id);
        broken.keep(read.map_err(|e| format!("{label}{}", e.trim_start_matches(&label))));
    }
    // The name of a token that a broken file defines is not a mistake of the
    // layout.
    let from_tokens = |error: &str| {
        !whole
            && ["unknown colour token", "unknown font token"]
                .iter()
                .any(|said| error.contains(said))
    };
    for diag in diags {
        warnings.push(format!(
            "UI token `{}` overridden by `{}` (previously set by `{}`)",
            diag.token, diag.winner_mod, diag.earlier_mod
        ));
    }
    let layout_tokens = tokens.as_layout_tokens();
    let mut layout_count = 0usize;
    let mut surface_replacers: std::collections::BTreeMap<ui::assets::Surface, Vec<&str>> =
        std::collections::BTreeMap::new();
    let mut surface_layout_mods: std::collections::BTreeMap<ui::assets::Surface, Vec<&str>> =
        std::collections::BTreeMap::new();
    for (manifest, source, files) in &sources {
        for surface in ui::assets::Surface::ALL {
            if manifest.replaces.iter().any(|r| r == surface.as_str()) {
                surface_replacers
                    .entry(surface)
                    .or_default()
                    .push(manifest.id.as_str());
            }
        }
        if files.is_empty() {
            if manifest.capabilities.ui {
                warnings.push(format!(
                    "{}: `capabilities.ui = true` but no `ui/` folder found",
                    manifest.id
                ));
            }
            continue;
        }
        let layouts = files.iter().filter_map(|rel| {
            let name = rel.get("ui/".len()..)?;
            (!name.contains('/') && name.to_ascii_lowercase().ends_with(".toml"))
                .then_some((rel, name))
        });
        let parsed = layouts.map(|(rel, file_name)| {
            for surface in ui::assets::Surface::ALL {
                let stem = format!("{}.toml", surface.layout_name());
                if file_name.eq_ignore_ascii_case(&stem) {
                    surface_layout_mods
                        .entry(surface)
                        .or_default()
                        .push(manifest.id.as_str());
                }
            }
            let text = source
                .read_to_string(rel, MAX_ENTRY_UNCOMPRESSED as u64)
                .map_err(|e| format!("{}: read {rel}: {e}", manifest.id))?;
            let label = format!("{}/ui/{file_name}", manifest.id);
            ui::layout_files::parse(&label, &text, &layout_tokens).map(drop)
        });
        let mut parsed: Vec<Result<(), String>> = parsed.collect();
        let screens = files.iter().filter(|rel| is_in_screens(rel));
        parsed.extend(screens.map(|rel| screen_read(manifest, source, rel, &layout_tokens)));
        if files.iter().any(|rel| is_in_screens(rel)) && !shows_screens(manifest) {
            warnings.push(format!(
                "{}: the mod has a screen in `ui/screens/`, but `[requires].interfaces` does not name `{}`, so its code cannot open the screen or fill its tables",
                manifest.id,
                mod_abi::screens::SCREENS_CAPABILITY
            ));
        }
        let parsed = parsed
            .into_iter()
            .filter(|read| !read.as_ref().is_err_and(|error| from_tokens(error)));
        layout_count += broken.keep(level_data::every(parsed)).len();
    }
    for (surface, replacers) in &surface_replacers {
        if let Some((winner, earlier)) = replacers.split_last() {
            for prev in earlier {
                if prev != winner {
                    warnings.push(format!(
                        "Surface replacement conflict: `{winner}` overrides `{prev}` (both declare `replaces = [\"{}\"]`)",
                        surface.as_str()
                    ));
                }
            }
        }
    }
    for (surface, layout_mods) in &surface_layout_mods {
        if let Some((winner, earlier)) = layout_mods.split_last() {
            for prev in earlier {
                if prev != winner {
                    warnings.push(format!(
                        "Surface layout conflict: `{winner}/ui/{}.toml` overrides `{prev}/ui/{}.toml`",
                        surface.layout_name(),
                        surface.layout_name(),
                    ));
                }
            }
        }
    }
    layout_count
}

/// Whether the file `rel` of a mod is one of its screens.
fn is_in_screens(rel: &str) -> bool {
    let is_toml = rel.to_ascii_lowercase().ends_with(".toml");
    is_toml && rel.starts_with(ui::screen_files::FOLDER)
}

/// Whether the mod may open screens and fill their tables.
fn shows_screens(manifest: &ModManifest) -> bool {
    (manifest.requires_interfaces.iter())
        .chain(&manifest.optional_requires_interfaces)
        .any(|named| named == mod_abi::screens::SCREENS_CAPABILITY)
}

/// Reads the screen in the file `rel` of a mod, and looks whether the mod has the input that
/// opens it.
fn screen_read(
    manifest: &ModManifest,
    source: &record::ModSource,
    rel: &str,
    tokens: &ui::layout_files::Tokens,
) -> Result<(), String> {
    let label = format!("{}/{rel}", manifest.id);
    let name = ui::screen_files::name_of_file(rel).ok_or_else(|| {
        format!(
            "{label}: the name of a screen has 1 to {} small letters, digits, `_`, `-` and `.`",
            mod_abi::screens::MOST_NAME_BYTES
        )
    })?;
    let text = source
        .read_to_string(rel, MAX_ENTRY_UNCOMPRESSED as u64)
        .map_err(|why| format!("{}: read {rel}: {why}", manifest.id))?;
    let screen = ui::screen_files::parse((&manifest.id, name), &label, &text, tokens)?;
    let Some(input) = screen.open_input else {
        return Ok(());
    };
    let is_there = (manifest.inputs.iter()).any(|spec| spec.id.eq_ignore_ascii_case(&input));
    match is_there {
        true => Ok(()),
        false => Err(format!(
            "{label}: [screen]: `open_input` is \"{input}\", but `mod.toml` has no `[inputs.{input}]`"
        )),
    }
}

/// Validates `[inputs.<id>]` declarations across `mods`: default key binding
/// names, `cast` power labels, and the 48-held-input cap across the profile.
fn inputs_checked(
    mods: &[(&ModManifest, &Path)],
    defined: &BTreeSet<String>,
    table: &dyn Fn(&str) -> Defined,
) -> Result<(), String> {
    let mut solved = Vec::with_capacity(mods.len());
    for (manifest, dir) in mods {
        for spec in &manifest.inputs {
            if !spec.default_key.is_empty()
                && kjk_game::settings::mod_key_binding(&spec.default_key).is_none()
            {
                return Err(format!(
                    "{}: `[inputs.{}].default_key` ({:?}) is not a valid key binding",
                    manifest.id, spec.id, spec.default_key
                ));
            }
            if let record::ModInputKind::Cast { power } = &spec.kind {
                let upper = power.to_ascii_uppercase();
                let found = if defined.contains(&upper) {
                    Defined::Yes
                } else {
                    table(&upper)
                };
                if found == Defined::No {
                    return Err(format!(
                        "{}: `[inputs.{}]` casts power `{power}`, which is not a row of `spells.2da`",
                        manifest.id, spec.id
                    ));
                }
            }
        }
        solved.push(record::SolvedMod {
            manifest: (*manifest).clone(),
            root: dir.to_path_buf(),
            profile_index: None,
        });
    }
    session::mod_hooks::resolve_inputs(&solved)?;
    session::mod_hooks::resolve_components(&solved)?;
    Ok(())
}

/// Checks the text keys that the records of `files` name. Returns how many lines
/// the mods add and the warnings, or the first error.
///
/// A text key of a mod's own ID whose line its text files do not define is an
/// error. A text key of another mod's ID that no mod checked here defines is an
/// error in a profile and a warning for one mod alone (`alone`), because another
/// mod of a profile may define it.
fn text_checked(files: &ModFiles, alone: bool) -> Result<(usize, Vec<String>), String> {
    let defined: BTreeSet<(&str, &str)> = (files.texts.iter())
        .map(|line| (line.by.as_str(), line.key.as_str()))
        .collect();
    let mut warnings = Vec::new();
    for (by, patch) in &files.patches {
        for (id, key) in record::patch_text_keys(patch) {
            if defined.contains(&(id.as_str(), key.as_str())) {
                continue;
            }
            let missing = format!(
                "{}: {} names the text key `@{id}.{key}`, which no mod's text files define",
                patch.source_file, patch.record
            );
            match alone && id != *by {
                true => warnings.push(format!(
                    "{missing}. Another mod in the load order must define it"
                )),
                false => return Err(missing),
            }
        }
    }
    Ok((defined.len(), warnings))
}

/// What `kjk mod check` found of the mods' scripts with the game
/// installed.
struct ScriptCheck {
    /// How many scripts compiled, or `None` when nothing was compiled.
    compiled: Option<usize>,
    /// Why nothing was compiled, when `compiled` is `None`.
    not_compiled: &'static str,
    warnings: Vec<String>,
}

impl ScriptCheck {
    /// The result when the scripts were not compiled, for the reason `why`.
    fn skipped(why: &'static str) -> ScriptCheck {
        ScriptCheck {
            compiled: None,
            not_compiled: why,
            warnings: Vec::new(),
        }
    }

    /// Why the scripts were not compiled, or `None` when they were. `game` is
    /// the name or the key of the game in the text.
    fn skipped_text(&self, game: &str) -> Option<String> {
        self.compiled.is_none().then(|| {
            format!(
                "scripts not compiled, because {}",
                self.not_compiled.replace("{game}", game)
            )
        })
    }
}

/// What `kjk mod check` found of Jedi Academy assets referenced by mods'
/// level files (`areas/*.toml` Jedi Academy props and effects, or the
/// `ja_assets` capability; decision D25).
pub(crate) struct JaCheck {
    /// How many Jedi Academy assets were verified against an install, or
    /// `None` when checks were skipped because Jedi Academy is missing.
    checked: Option<usize>,
    /// Why checks were skipped when `checked` is `None`.
    not_checked: &'static str,
}

impl JaCheck {
    fn skipped(why: &'static str) -> Self {
        Self {
            checked: None,
            not_checked: why,
        }
    }

    /// Why the assets were not checked, or `None` when they were.
    fn skipped_text(&self) -> Option<String> {
        self.checked.is_none().then(|| {
            format!(
                "Jedi Academy asset checks skipped, because {}",
                self.not_checked
            )
        })
    }
}

/// What `kjk mod check` found of KOTOR source rooms referenced by `maps/*.toml`.
pub(crate) struct MapRoomCheck {
    /// How many KOTOR room models were verified against the stock install, or
    /// `None` when checks were skipped because no game install was found.
    kotor_checked: Option<usize>,
    /// Why checks were skipped when `kotor_checked` is `None`.
    not_checked: &'static str,
}

impl MapRoomCheck {
    fn skipped(why: &'static str) -> Self {
        Self {
            kotor_checked: None,
            not_checked: why,
        }
    }

    /// Why the rooms were not checked, or `None` when they were. `game` is the
    /// name or the key of the game in the text.
    fn skipped_text(&self, game: &str) -> Option<String> {
        self.kotor_checked.is_none().then(|| {
            format!(
                "KOTOR map room checks skipped, because {}",
                self.not_checked.replace("{game}", game)
            )
        })
    }
}

/// The checks that need an installed game.
struct InstallChecks<'a> {
    scripts: &'a ScriptCheck,
    ja: &'a JaCheck,
    rooms: &'a MapRoomCheck,
}

impl InstallChecks<'_> {
    /// Why some of the checks were skipped. `game` is the name or the key of
    /// the game in the texts.
    fn skipped(&self, game: &str) -> Vec<String> {
        [
            self.scripts.skipped_text(game),
            self.ja.skipped_text(),
            self.rooms.skipped_text(game),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// The skipped checks as lines of the text output.
    fn notes(&self, game: Game) -> impl Iterator<Item = String> {
        (self.skipped(game_name(game)).into_iter()).map(|skipped| format!("note: {skipped}"))
    }

    /// How many things the checks looked at, for [`summary_line`].
    fn counts(&self) -> [(usize, &'static str); 3] {
        [
            (self.scripts.compiled.unwrap_or(0), "compiled script"),
            (self.ja.checked.unwrap_or(0), "checked Jedi Academy asset"),
            (self.rooms.kotor_checked.unwrap_or(0), "checked KOTOR room"),
        ]
    }
}

/// The line that says what a check found in `what`. It names only the things
/// of `found` that are there, and always the number of warnings.
fn summary_line<'a>(
    ok: bool,
    what: &str,
    found: impl Iterator<Item = (usize, &'a str)>,
    warnings: usize,
) -> String {
    let counts: Vec<String> = found
        .filter(|(number, _)| *number > 0)
        .chain([(warnings, "warning")])
        .map(|(number, thing)| count(number, thing))
        .collect();
    let answer = if ok { "OK" } else { "Error" };
    format!("{answer}: {what}: {}.", counts.join(", "))
}

/// Validates every mod's level files (`areas/`, `lighting/`, `bakes/`,
/// `maps/`, `ja/`) offline and merges `areas/`, `maps/`, `ja/cuts/`,
/// `lighting/kinds.toml` and `bakes/` across `mods` in load order so every
/// entry or unit that a later mod replaces or removes in an earlier mod is
/// reported.
fn profile_level_files_checked(
    mods: &[(&ModManifest, &Path)],
) -> Result<(usize, Vec<level_data::Change>), String> {
    let mut total_files = 0usize;
    let mut area_layers: BTreeMap<String, Vec<(String, level_data::AreaFile)>> = BTreeMap::new();
    let mut map_layers: BTreeMap<String, Vec<(String, level_data::MapFile)>> = BTreeMap::new();
    let mut cut_layers: BTreeMap<String, Vec<(String, level_data::CutFile)>> = BTreeMap::new();
    let mut kind_layers: Vec<(String, level_data::KindsFile)> = Vec::new();
    let mut bake_layers: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for &(manifest, root) in mods {
        let source = record::ModSource::open(root)?;
        let summary = record::check_level_files(manifest, &source)?;
        total_files += summary.files;
        if summary.files == 0 {
            continue;
        }
        for (rel, text) in source.texts("areas", ".toml", false)? {
            if let Some(Ok(level_data::LevelPath::Area(module))) = level_data::LevelPath::of(&rel) {
                let area = level_data::AreaFile::parse(&text)
                    .map_err(|err| format!("mod {}: {rel}: {err}", manifest.id))?;
                area_layers
                    .entry(module)
                    .or_default()
                    .push((manifest.id.clone(), area));
            }
        }
        for (rel, text) in source.texts("maps", ".toml", false)? {
            if let Some(Ok(level_data::LevelPath::Map(module))) = level_data::LevelPath::of(&rel) {
                let map = level_data::MapFile::parse(&text)
                    .map_err(|err| format!("mod {}: {rel}: {err}", manifest.id))?;
                map_layers
                    .entry(module)
                    .or_default()
                    .push((manifest.id.clone(), map));
            }
        }
        for (rel, text) in source.texts("ja/cuts", ".toml", false)? {
            if let Some(Ok(level_data::LevelPath::Cut(stem))) = level_data::LevelPath::of(&rel) {
                let cut = level_data::CutFile::parse(&text)
                    .map_err(|err| format!("mod {}: {rel}: {err}", manifest.id))?;
                cut_layers
                    .entry(stem)
                    .or_default()
                    .push((manifest.id.clone(), cut));
            }
        }
        for (rel, text) in source.texts("lighting", ".toml", false)? {
            if rel.eq_ignore_ascii_case("lighting/kinds.toml") {
                let kinds = level_data::KindsFile::parse(&text)
                    .map_err(|err| format!("mod {}: {rel}: {err}", manifest.id))?;
                kind_layers.push((manifest.id.clone(), kinds));
            }
        }
        let mut bake_modules = BTreeSet::new();
        for rel in source.list_subdir("bakes", "")? {
            if let Some(Ok(level_data::LevelPath::Bake { module, .. })) =
                level_data::LevelPath::of(&rel)
            {
                bake_modules.insert(module);
            }
        }
        for module in bake_modules {
            bake_layers
                .entry(module)
                .or_default()
                .push(manifest.id.clone());
        }
    }

    let mut changes = Vec::new();
    for layers in area_layers.values() {
        if let Some(merged) =
            level_data::merge_areas(layers.iter().map(|(id, area)| (id.as_str(), area)))
        {
            changes.extend(merged.changes);
        }
    }
    for (module, layers) in &map_layers {
        let file = format!("maps/{module}.toml");
        if let Some(merged) =
            level_data::merge_unit(&file, layers.iter().map(|(id, map)| (id.as_str(), map)))
        {
            changes.extend(merged.changes);
        }
    }
    for (stem, layers) in &cut_layers {
        let file = format!("ja/cuts/{stem}.toml");
        if let Some(merged) =
            level_data::merge_unit(&file, layers.iter().map(|(id, cut)| (id.as_str(), cut)))
        {
            changes.extend(merged.changes);
        }
    }
    let merged_kinds =
        level_data::merge_kinds(kind_layers.iter().map(|(id, kinds)| (id.as_str(), kinds)));
    changes.extend(merged_kinds.changes);
    for (module, owners) in bake_layers {
        let file = format!("bakes/{module}/");
        let mut prev: Option<String> = None;
        for by in owners {
            if let Some(from) = prev.replace(by.clone()) {
                changes.push(level_data::Change {
                    file: file.clone(),
                    entry: String::new(),
                    from,
                    by,
                    removed: false,
                });
            }
        }
    }
    Ok((total_files, changes))
}

/// Validates navigation links in every mod's `areas/<module>.toml` against
/// `collision::jumps::min_run_speed_mps` (decisions D6 and D22). Refuses
/// links whose rise exceeds 1.27 m or whose minimum running speed exceeds
/// `JA_RUN_SPEED_MPS` (6.35 m/s), and emits a warning when a jump link needs
/// more than KOTOR's normal 4.0 m/s running speed.
fn area_links_checked(
    mods: &[(&ModManifest, &Path)],
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    use collision::jumps::{JA_RUN_SPEED_MPS, KOTOR_RUN_SPEED_MPS, PLAIN_JUMP, min_run_speed_mps};
    use level_data::area::LinkKind;

    for &(manifest, root) in mods {
        let source = record::ModSource::open(root)?;
        for (rel, text) in source.texts("areas", ".toml", false)? {
            if !matches!(
                level_data::LevelPath::of(&rel),
                Some(Ok(level_data::LevelPath::Area(_)))
            ) {
                continue;
            }
            let area = level_data::AreaFile::parse(&text)
                .map_err(|err| format!("mod {}: {rel}: {err}", manifest.id))?;
            for link in &area.links {
                let drop = link.kind == LinkKind::Drop;
                let min_speed =
                    min_run_speed_mps(link.from, link.to, PLAIN_JUMP, drop).map_err(|why| {
                        format!("mod {}: {rel}: link {:?}: {why}", manifest.id, link.name)
                    })?;
                if link.kind == LinkKind::Jump {
                    if min_speed > JA_RUN_SPEED_MPS {
                        return Err(format!(
                            "mod {}: {rel}: jump link {:?} needs at least {min_speed:.2} m/s, which exceeds the maximum running speed of {JA_RUN_SPEED_MPS:.2} m/s",
                            manifest.id, link.name
                        ));
                    }
                    if min_speed > KOTOR_RUN_SPEED_MPS {
                        warnings.push(format!(
                            "mod {}: {rel}: jump link {:?} needs at least {min_speed:.2} m/s, above KOTOR's normal {KOTOR_RUN_SPEED_MPS:.1} m/s running speed",
                            manifest.id, link.name
                        ));
                    } else if let Ok(rev_speed) =
                        min_run_speed_mps(link.to, link.from, PLAIN_JUMP, false)
                        && rev_speed > KOTOR_RUN_SPEED_MPS
                        && rev_speed <= JA_RUN_SPEED_MPS
                    {
                        warnings.push(format!(
                            "mod {}: {rel}: jump link {:?} return jump needs at least {rev_speed:.2} m/s, above KOTOR's normal {KOTOR_RUN_SPEED_MPS:.1} m/s running speed",
                            manifest.id, link.name
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

/// Checks every map recipe (`maps/<module>.toml`) across `mods`:
/// - Every Jedi Academy room must name a cut (and a room within that cut)
///   provided by the mod or a required mod.
/// - Every KOTOR room must name a room model that exists in the stock game
///   install (skipped cleanly without a warning when no install is present).
pub(crate) fn maps_and_cuts_checked(
    game: Game,
    mods: &[(&ModManifest, &Path)],
    alone: bool,
    discovery: &vfs::Discovery,
    warnings: &mut Vec<String>,
) -> Result<MapRoomCheck, String> {
    let mut maps: BTreeMap<String, (String, String, level_data::MapFile)> = BTreeMap::new();
    let mut cuts_by_level: BTreeMap<String, level_data::CutFile> = BTreeMap::new();
    let mut has_unfound_required = false;

    for &(manifest, root) in mods {
        let source = record::ModSource::open(root)?;
        for (rel, text) in source.texts("ja/cuts", ".toml", false)? {
            let Some(Ok(level_data::LevelPath::Cut(_))) = level_data::LevelPath::of(&rel) else {
                continue;
            };
            let cut = level_data::CutFile::parse(&text)
                .map_err(|err| format!("mod {}: {rel}: {err}", manifest.id))?;
            cuts_by_level.insert(map_build::ja_files::level_path(&cut.level), cut);
        }
        for (rel, text) in source.texts("maps", ".toml", false)? {
            let Some(Ok(level_data::LevelPath::Map(module))) = level_data::LevelPath::of(&rel)
            else {
                continue;
            };
            let map = level_data::MapFile::parse(&text)
                .map_err(|err| format!("mod {}: {rel}: {err}", manifest.id))?;
            maps.insert(module, (manifest.id.clone(), rel, map));
        }

        // When checking a single mod that declares required mods, also load
        // cuts from any required mod sitting beside it on disk.
        if alone && !manifest.requires_mods.is_empty() {
            // The folder of a mod that is named as `my_mod` or `.` has no parent in its name.
            let whole = std::path::absolute(root).map_err(|error| error.to_string())?;
            for req_id in &manifest.requires_mods {
                let beside = whole.parent();
                let found_req = beside.and_then(|dir| find_sibling_mod(dir, req_id));
                let Some(req_path) = found_req else {
                    has_unfound_required = true;
                    continue;
                };
                if let Ok(req_source) = record::ModSource::open(&req_path)
                    && let Ok(req_cuts) = req_source.texts("ja/cuts", ".toml", false)
                {
                    for (rel, text) in req_cuts {
                        if let Some(Ok(level_data::LevelPath::Cut(_))) =
                            level_data::LevelPath::of(&rel)
                            && let Ok(cut) = level_data::CutFile::parse(&text)
                        {
                            cuts_by_level
                                .entry(map_build::ja_files::level_path(&cut.level))
                                .or_insert(cut);
                        }
                    }
                }
            }
        }
    }

    let mut kotor_rooms: Vec<(String, String, String)> = Vec::new();
    for (mod_id, rel, map) in maps.values() {
        for room in &map.rooms {
            match &room.source {
                level_data::map::RoomSource::Ja { level, room: name } => {
                    let norm = map_build::ja_files::level_path(level);
                    match cuts_by_level.get(&norm) {
                        Some(cut) => {
                            let valid_room =
                                cut.rest == *name || cut.rooms.iter().any(|r| r == name);
                            if !valid_room {
                                return Err(format!(
                                    "mod {mod_id}: {rel}: Jedi Academy room {name:?} is not defined in the cut for `{norm}`"
                                ));
                            }
                        }
                        None if alone && has_unfound_required => {
                            warnings.push(format!(
                                "mod {mod_id}: {rel}: no cut for Jedi Academy level `{norm}` was found in this mod. A required mod must provide it; check the profile to verify"
                            ));
                        }
                        None => {
                            return Err(format!(
                                "mod {mod_id}: {rel}: Jedi Academy room {name:?} references `{norm}`, which has no cut file in `ja/cuts/`"
                            ));
                        }
                    }
                }
                level_data::map::RoomSource::Kotor { model } => {
                    kotor_rooms.push((mod_id.clone(), rel.clone(), model.clone()));
                }
            }
        }
    }

    if kotor_rooms.is_empty() || !matches!(game, Game::Kotor1 | Game::Kotor2) {
        return Ok(MapRoomCheck {
            kotor_checked: Some(0),
            not_checked: "",
        });
    }
    let Some(found) = discovery.get(game) else {
        return Ok(MapRoomCheck::skipped("no {game} install was found"));
    };
    let index = DirIndex::of_install(found).map_err(|err| err.to_string())?;
    let stock = map_build::StockKotorSource::new(game, &index, TextureQuality::High);
    for (mod_id, rel, model) in &kotor_rooms {
        if !stock.has_room(model)? {
            return Err(format!(
                "mod {mod_id}: {rel}: KOTOR room model `{model}` was not found in the stock {} install",
                game.key()
            ));
        }
    }
    Ok(MapRoomCheck {
        kotor_checked: Some(kotor_rooms.len()),
        not_checked: "",
    })
}

/// Finds a sibling required mod in `dir` by folder name, exact `{req_id}.kjkmod`,
/// or a versioned `{req_id}-*.kjkmod` archive produced by `kjk mod pack`.
fn find_sibling_mod(dir: &Path, req_id: &str) -> Option<PathBuf> {
    let folder = dir.join(req_id);
    if folder.is_dir() {
        return Some(folder);
    }
    let packed = dir.join(format!("{req_id}.kjkmod"));
    if packed.is_file() {
        return Some(packed);
    }
    let prefix = format!("{req_id}-");
    let mut candidates: Vec<PathBuf> = fs::read_dir(dir)
        .ok()?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(&prefix) && name.ends_with(".kjkmod"))
        })
        .collect();
    candidates.sort();
    for path in &candidates {
        if let Ok(source) = record::ModSource::open(path)
            && let Ok(bytes) = source.read_file("mod.toml", 64 * 1024)
            && let Ok(text) = std::str::from_utf8(&bytes)
            && let Ok(manifest) = record::ModManifest::from_toml(text)
            && manifest.id == req_id
        {
            return Some(path.clone());
        }
    }
    candidates.into_iter().next()
}

/// Checks Jedi Academy prop models, ambient effects, cut `.bsp` digests and
/// map sky boxes referenced in `mods` against an installed Jedi Academy copy
/// (decision D25). When no Jedi Academy install is found, returns
/// [`JaCheck::skipped`] without adding a warning so `kjk mod check --strict`
/// still passes.
pub(crate) fn ja_assets_checked(
    mods: &[(&ModManifest, &Path)],
    discovery: &vfs::Discovery,
) -> Result<JaCheck, String> {
    let mut needs_ja = false;
    let mut refs: Vec<(String, String, String)> = Vec::new();
    let mut cuts: BTreeMap<String, (String, String, level_data::CutFile)> = BTreeMap::new();
    let mut skies: BTreeMap<String, Option<(String, String, String, String)>> = BTreeMap::new();
    for &(manifest, root) in mods {
        if manifest.capabilities.ja_assets {
            needs_ja = true;
        }
        let source = record::ModSource::open(root)?;
        for (rel, text) in source.texts("areas", ".toml", false)? {
            let Some(Ok(level_data::LevelPath::Area(_))) = level_data::LevelPath::of(&rel) else {
                continue;
            };
            let area = level_data::AreaFile::parse(&text)
                .map_err(|err| format!("mod {}: {rel}: {err}", manifest.id))?;
            for prop in &area.props {
                if prop.source == level_data::area::Source::Ja {
                    needs_ja = true;
                    refs.push((
                        manifest.id.clone(),
                        rel.clone(),
                        fmt_ja::game_path(&prop.model),
                    ));
                }
            }
            for effect in &area.effects {
                needs_ja = true;
                refs.push((
                    manifest.id.clone(),
                    rel.clone(),
                    format!("effects/{}.efx", effect.played_name()),
                ));
            }
        }
        for (rel, text) in source.texts("ja/cuts", ".toml", false)? {
            let Some(Ok(level_data::LevelPath::Cut(_))) = level_data::LevelPath::of(&rel) else {
                continue;
            };
            let cut = level_data::CutFile::parse(&text)
                .map_err(|err| format!("mod {}: {rel}: {err}", manifest.id))?;
            needs_ja = true;
            cuts.insert(
                map_build::ja_files::level_path(&cut.level),
                (manifest.id.clone(), rel, cut),
            );
        }
        for (rel, text) in source.texts("maps", ".toml", false)? {
            let Some(Ok(level_data::LevelPath::Map(module))) = level_data::LevelPath::of(&rel)
            else {
                continue;
            };
            let map = level_data::MapFile::parse(&text)
                .map_err(|err| format!("mod {}: {rel}: {err}", manifest.id))?;
            if map
                .rooms
                .iter()
                .any(|room| matches!(room.source, level_data::map::RoomSource::Ja { .. }))
            {
                needs_ja = true;
            }
            let entry = map.ja_sky.map(|farbox| {
                needs_ja = true;
                (manifest.id.clone(), rel, map.module, farbox)
            });
            skies.insert(module, entry);
        }
    }
    if !needs_ja {
        return Ok(JaCheck {
            checked: Some(0),
            not_checked: "",
        });
    }
    let Some(found) = discovery.get(Game::JediAcademy) else {
        return Ok(JaCheck::skipped("no Jedi Academy install was found"));
    };
    let index = DirIndex::of_install(found).map_err(|err| err.to_string())?;
    let stack = vfs::ja::JaStack::open(&index);
    let base = stack.base();
    for (mod_id, rel, asset) in &refs {
        if !base.contains_key(asset.as_str()) {
            return Err(format!(
                "mod {mod_id}: {rel}: Jedi Academy asset `{asset}` was not found in the Jedi Academy install"
            ));
        }
    }
    let files = map_build::ja_files::Files::with_store(&stack, None);
    for (mod_id, rel, cut) in cuts.values() {
        map_build::check_ja_cut_digest(&files, cut)
            .map_err(|err| format!("mod {mod_id}: {rel}: {err}"))?;
    }
    let mut sky_count = 0usize;
    for (mod_id, rel, module, farbox) in skies.values().flatten() {
        map_build::ja::build_sky(&files, module, farbox)
            .map_err(|err| format!("mod {mod_id}: {rel}: {err}"))?;
        sky_count += 1;
    }
    Ok(JaCheck {
        checked: Some(refs.len() + cuts.len() + sky_count),
        not_checked: "",
    })
}

/// Compiles the scripts of the solved mods `mods` against the clean install
/// of `profile`'s game with the profile's mod folders over it, as loading
/// the profile does. It reports each `spells.2da` row that `patches` add or
/// change whose impact script, as the merged table has it, no layer then
/// serves. A script that does not compile is an error, and so is a row of a
/// mod's `[wasm].rows` that the merged tables do not have
/// (`record::WasmSection::rows_checked`). Without an install
/// of the game nothing is checked. The profile's `tsl_patch` layers are not
/// run.
fn scripts_checked(
    profile: &Profile,
    base_dir: Option<&Path>,
    mods: &[record::SolvedMod],
    patches: &[(String, RecordPatch)],
    discovery: &vfs::Discovery,
) -> Result<ScriptCheck, String> {
    let game = profile.game;
    let rows = spells_rows(patches);
    let wasm_rows = crate::cli_mod_wasm::with_rows(mods);
    let mut scripts = 0;
    for solved in mods {
        scripts += record::mod_scripts(&solved.root, game)?.len();
    }
    let mut check = ScriptCheck {
        compiled: Some(0),
        not_compiled: "",
        warnings: Vec::new(),
    };
    if game == Game::JediAcademy || (scripts == 0 && rows.is_empty() && wasm_rows.is_empty()) {
        return Ok(check);
    }
    let Some(found) = discovery.get(game) else {
        return Ok(ScriptCheck::skipped("no {game} install was found"));
    };
    let index = DirIndex::of_install_for(found, profile).map_err(|err| err.to_string())?;
    let mount =
        vfs::profile::ProfileMount::stage(profile.clone(), base_dir, &found.data_root, None)
            .map_err(|err| err.to_string())?;
    let base = Resolver::base_with_profile(game, &index, TextureQuality::High, &mount)
        .map_err(|err| err.to_string())?;
    let db = record::RecordDB::build(game, &index, &base, mods).map_err(|err| err.to_string())?;
    let merged = match db.global_layer() {
        Some(layer) => base.with_layer(layer),
        None => base.clone(),
    };
    check.compiled = Some(db.scripts().count());
    let find = |table: &str, label: &str| merged.two_da(table)?.find("label", label);
    for (id, section) in wasm_rows {
        section.rows_checked(id, &find)?;
    }
    for (by, label, script) in impact_scripts(&rows, &merged) {
        if merged.find(&script, ResType::NCS).is_none() {
            check.warnings.push(format!(
                "{by}: the spells.2da row `{label}` names the impact script `{script}`, which no layer serves, so casting the power does nothing"
            ));
        }
    }
    Ok(check)
}

/// The `spells.2da` rows that `patches` add or change, by label, each with
/// the ID of the last mod whose patch names it.
fn spells_rows(patches: &[(String, RecordPatch)]) -> BTreeMap<String, String> {
    patches
        .iter()
        .filter_map(|(by, patch)| Some((spells_label(&patch.record)?, by.clone())))
        .collect()
}

/// The impact scripts of the rows `rows` (by label, with a mod's ID) in the
/// `spells.2da` that `merged` serves, as (mod ID, row label, script name).
/// A row with no impact script is left out.
fn impact_scripts(
    rows: &BTreeMap<String, String>,
    merged: &Resolver,
) -> Vec<(String, String, String)> {
    let Some(spells) = merged.two_da("spells") else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|(label, by)| {
            let at = spells.find("label", label)?;
            let script = spells.text(at, "impactscript")?.trim().to_ascii_lowercase();
            (!script.is_empty() && script != "****").then(|| (by.clone(), label.clone(), script))
        })
        .collect()
}

/// A profile named `name` of `game`'s clean install with `folders` on top,
/// each a layer's name and a mod folder, the last one highest. The
/// install's `override` folder and the Workshop are left out, so that other
/// mods on this machine change nothing.
pub(crate) fn clean_profile(game: Game, name: &str, folders: &[(&str, &Path)]) -> Profile {
    let layer = |name: &str, kind, path: Option<PathBuf>, enabled| ProfileLayer {
        name: name.into(),
        kind,
        path,
        namespace: None,
        enabled,
        hidden_files: Vec::new(),
    };
    let mut layers = vec![
        layer("base", LayerKind::Install, None, true),
        layer("override", LayerKind::Override, None, false),
        layer("workshop", LayerKind::Workshop, None, false),
    ];
    layers.extend(
        folders.iter().map(|(name, folder)| {
            layer(name, LayerKind::ModFolder, Some(folder.to_path_buf()), true)
        }),
    );
    Profile {
        schema_version: Profile::SCHEMA_VERSION,
        name: name.into(),
        game,
        layers,
        rules_override: None,
        foundation: Default::default(),
        manager: Default::default(),
    }
}

/// Compares `source` semantically against `against` across 2DA, GFF, TLK, ERF/MOD,
/// RIM, SSF, and NCS payloads via `patcher::parity::compare_payload`.
///
/// When `only_source` is true, only files present in `source` are checked (useful
/// when comparing a virtual overlay directory directly against a full patched install).
pub fn exec_legacy_parity(
    source: &Path,
    against: &Path,
    only_source: bool,
    format: OutputFormat,
) -> (ExitCode, String) {
    if !source.is_dir() {
        return parity_error(
            source,
            against,
            format,
            &format!("source directory does not exist: {}", source.display()),
        );
    }
    if !against.is_dir() {
        return parity_error(
            source,
            against,
            format,
            &format!("reference directory does not exist: {}", against.display()),
        );
    }

    let src_idx = match DirIndex::build(source) {
        Ok(idx) => idx,
        Err(err) => {
            return parity_error(
                source,
                against,
                format,
                &format!("indexing source {}: {err}", source.display()),
            );
        }
    };
    let ref_idx = match DirIndex::build(against) {
        Ok(idx) => idx,
        Err(err) => {
            return parity_error(
                source,
                against,
                format,
                &format!("indexing reference {}: {err}", against.display()),
            );
        }
    };

    let mut keys: BTreeSet<String> = BTreeSet::new();
    let iter = if only_source {
        Box::new(src_idx.iter()) as Box<dyn Iterator<Item = (&str, &Path)>>
    } else {
        Box::new(src_idx.iter().chain(ref_idx.iter())) as Box<dyn Iterator<Item = (&str, &Path)>>
    };
    for (rel, _) in iter {
        let name = rel.rsplit('/').next().unwrap_or(rel);
        if rel == "manifest.txt" || vfs::system_file(name) {
            continue;
        }
        keys.insert(rel.to_string());
    }

    let mut files_checked = 0usize;
    let mut differences = Vec::new();

    for rel in keys {
        files_checked += 1;
        let Some(src_path) = src_idx.get(&rel) else {
            differences.push(format!("{rel}: missing in source"));
            continue;
        };
        let Some(ref_path) = ref_idx.get(&rel) else {
            differences.push(format!("{rel}: missing in reference"));
            continue;
        };
        let src_bytes = match fs::read(src_path) {
            Ok(b) => b,
            Err(err) => {
                differences.push(format!("{rel}: reading source: {err}"));
                continue;
            }
        };
        let ref_bytes = match fs::read(ref_path) {
            Ok(b) => b,
            Err(err) => {
                differences.push(format!("{rel}: reading reference: {err}"));
                continue;
            }
        };
        let restype = rel
            .rsplit_once('.')
            .and_then(|(_, ext)| ResType::from_extension(ext));
        if let Some(detail) = patcher::parity::compare_payload(restype, &src_bytes, &ref_bytes) {
            differences.push(format!("{rel}: {detail}"));
        }
    }

    let ok = differences.is_empty();
    let code = if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    };
    let out = match format {
        OutputFormat::Json => mod_reports::checked(json!({
            "status": if ok { "ok" } else { "mismatch" },
            "source": source.to_string_lossy(),
            "against": against.to_string_lossy(),
            "only_source": only_source,
            "files_checked": files_checked,
            "differences": differences,
            "error": (!ok).then(|| format!("{} files are different.", differences.len())),
            "hint": (!ok).then_some("read `differences`, which names each file"),
        }))
        .to_string(),
        OutputFormat::Text => {
            if ok {
                format!(
                    "ok: {files_checked} resource(s) matched semantically ({} vs {})",
                    source.display(),
                    against.display()
                )
            } else {
                format!(
                    "mismatch: {files_checked} resource(s) compared, {} difference(s): {}",
                    differences.len(),
                    differences.join("; ")
                )
            }
        }
    };
    (code, out)
}

fn check_error(path: &Path, kind: &str, format: OutputFormat, err: &str) -> (ExitCode, String) {
    let err = mod_reports::one_line_each(err);
    let out = match format {
        OutputFormat::Json => mod_reports::checked(json!({
            "status": "error",
            "kind": kind,
            "path": path.to_string_lossy(),
            "error": err,
        }))
        .to_string(),
        OutputFormat::Text => err,
    };
    (ExitCode::from(2), out)
}

fn parity_error(
    source: &Path,
    against: &Path,
    format: OutputFormat,
    err: &str,
) -> (ExitCode, String) {
    let out = match format {
        OutputFormat::Json => mod_reports::checked(json!({
            "status": "error",
            "source": source.to_string_lossy(),
            "against": against.to_string_lossy(),
            "error": err,
            "error_code": ErrorCode::BadRequest,
            "hint": "name two folders that kjk can read",
        }))
        .to_string(),
        OutputFormat::Text => err.to_string(),
    };
    (ExitCode::from(2), out)
}

fn resolve_profile_path(base: &Path, path: &Path) -> PathBuf {
    if path.is_relative() {
        base.join(path)
    } else {
        path.to_path_buf()
    }
}

fn has_tsl_patch_payload(dir: &Path) -> Result<bool, String> {
    let entries = fs::read_dir(dir)
        .map_err(|err| format!("reading tsl_patch folder {}: {err}", dir.display()))?;
    for entry in entries {
        let entry =
            entry.map_err(|err| format!("reading tsl_patch entry in {}: {err}", dir.display()))?;
        let Some(name) = entry.file_name().to_str().map(str::to_ascii_lowercase) else {
            continue;
        };
        let p = entry.path();
        if name == "tslpatchdata" && p.is_dir() {
            return Ok(true);
        }
        if matches!(name.as_str(), "changes.ini" | "namespaces.ini") && p.is_file() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Benchmarks unmodded sim step/rewind latency and (when `path` is given) the
/// `[wasm]` and `[view_wasm]` modules of a mod folder or `mod.toml`.
#[cfg(feature = "probes")]
pub fn exec_bench(
    path: Option<&Path>,
    ticks: u64,
    runs: usize,
    rewind: u64,
    actors: u32,
    format: OutputFormat,
) -> (ExitCode, String) {
    let actors = actors.max(4);
    let ticks = ticks.max(1);
    let runs = runs.max(1);
    let rewind = rewind.min(ticks);

    let bench_err = |msg: &str| bench_error(format, ErrorCode::ModInvalid, msg, None);

    let mut mod_id: Option<String> = None;
    let mut mod_hooks: Option<session::mod_hooks::ProfileMods> = None;
    let mut view_stats: Option<session::mod_hooks::ViewBenchStats> = None;
    let mut rules = RuleBook::default();

    if let Some(raw_path) = path {
        let (mod_dir, manifest_path) = if raw_path.is_dir() {
            (raw_path.to_path_buf(), raw_path.join("mod.toml"))
        } else {
            (folder_of(raw_path).to_path_buf(), raw_path.to_path_buf())
        };
        let manifest_text = match fs::read_to_string(&manifest_path) {
            Ok(text) => text,
            Err(err) => {
                return bench_err(&format!("reading {}: {err}", manifest_path.display()));
            }
        };
        let manifest = match ModManifest::from_toml(&manifest_text) {
            Ok(m) => m,
            Err(err) => {
                return bench_err(&format!("parsing {}: {err}", manifest_path.display()));
            }
        };
        let source = record::ModSource::Dir(mod_dir.clone());
        if let Err(err) = apply_rule_files(&source, &mod_dir, Some(&manifest.id), &mut rules) {
            return bench_err(&format!("loading rules for {}: {err}", manifest.id));
        }

        if let Some(wasm_section) = &manifest.wasm {
            let bytes = match record::read_wasm_module(&manifest.id, &mod_dir, wasm_section) {
                Ok(b) => b,
                Err(err) => return bench_err(&err),
            };
            let digest = *blake3::hash(&bytes).as_bytes();
            let wasm_mod = session::mod_hooks::WasmMod {
                id: manifest.id.clone(),
                load_index: 0,
                module: mod_dir.join(&wasm_section.module),
                section: wasm_section.clone(),
                digest,
                bytes: bytes.into(),
                requires: manifest.requires_interfaces.clone(),
            };
            let solved = vec![record::SolvedMod {
                manifest: manifest.clone(),
                root: mod_dir.clone(),
                profile_index: Some(0),
            }];
            let inputs = match session::mod_hooks::resolve_inputs(&solved) {
                Ok(i) => i,
                Err(err) => return bench_err(&err),
            };
            let components = match session::mod_hooks::resolve_components(&solved) {
                Ok(c) => c,
                Err(err) => return bench_err(&err),
            };
            let no_rows = |_: &str, _: &str| None;
            let compiled = match session::mod_hooks::hooks_of_full(
                &rules,
                &[wasm_mod],
                &no_rows,
                digest,
                &inputs,
                &components,
            ) {
                Ok(p) => p,
                Err(err) => return bench_err(&err),
            };
            mod_hooks = Some(compiled);
        }

        if let Some(view_section) = &manifest.view_wasm {
            let bytes = match record::read_view_wasm_module(&manifest.id, &mod_dir, view_section) {
                Ok(b) => b,
                Err(err) => return bench_err(&err),
            };
            let frames = (ticks as usize).clamp(30, 240);
            match session::mod_hooks::bench_view_module(&manifest.id, &bytes, frames) {
                Ok(stats) => view_stats = Some(stats),
                Err(err) => return bench_err(&err),
            }
        }

        mod_id = Some(manifest.id);
    }

    let (level, start) = ::sim_probes::timing::crowd(actors, false, 0);
    let rules_arc = std::sync::Arc::new(rules);
    let make_world = || {
        sim::SimWorld::from_snapshot_with_rules(
            &start,
            level.clone(),
            std::sync::Arc::clone(&rules_arc),
        )
        .expect("bench world")
    };
    let no_input = |_tick: u64| sim::TickInput::default();
    let scene = ::sim_probes::timing::Scene {
        level: &level,
        start: &start,
        world: &make_world,
        rate: sim::TickRate::default(),
        input: ::sim_probes::timing::Input::ByTick(&no_input),
        ticks,
        rewind,
    };

    let baseline_hooks = || sim::hooks::Hooks::default();
    let modded_hooks = || {
        mod_hooks
            .as_ref()
            .map(sim::hooks::ModHooks::hooks)
            .unwrap_or_else(sim::hooks::Hooks::default)
    };
    let mut cases = vec![::sim_probes::timing::Case {
        name: "baseline",
        hooks: &baseline_hooks,
    }];
    let mod_case_label = mod_id.clone().unwrap_or_else(|| "mod".to_string());
    if mod_hooks.is_some() {
        cases.push(::sim_probes::timing::Case {
            name: &mod_case_label,
            hooks: &modded_hooks,
        });
    }
    let timed = ::sim_probes::timing::time(&scene, &cases, runs);

    let mut sections = serde_json::Map::new();
    let sim_cases: Vec<serde_json::Value> = timed
        .iter()
        .map(|row| {
            json!({
                "name": row.name,
                "step_median_us": row.step_us,
                "rewind_median_us": row.rewind_us,
                "end_hash": format!("{:?}", row.end),
            })
        })
        .collect();
    sections.insert(
        "sim".to_string(),
        json!({
            "actors": actors,
            "ticks": ticks,
            "runs": runs,
            "rewind_ticks": rewind,
            "cases": sim_cases,
        }),
    );
    if let Some(vs) = &view_stats {
        sections.insert(
            "view".to_string(),
            json!({
                "frames": vs.frames,
                "p50_us": vs.p50_us,
                "p95_us": vs.p95_us,
                "avg_fuel": vs.avg_fuel,
            }),
        );
    }

    let out = match format {
        OutputFormat::Json => mod_reports::checked(json!({
            "schema_version": 1,
            "status": "ok",
            "mod_id": mod_id,
            "sections": sections,
        }))
        .to_string(),
        OutputFormat::Text => {
            let mut text = String::new();
            text.push_str(&::sim_probes::timing::header(rewind));
            text.push_str(&::sim_probes::timing::rows(actors as usize, &timed));
            if let Some(vs) = &view_stats {
                text.push_str(&format!(
                    "\nview_wasm ({} frames): p50={:.1} us  p95={:.1} us  avg_fuel={:.0}\n",
                    vs.frames, vs.p50_us, vs.p95_us, vs.avg_fuel
                ));
            }
            text
        }
    };
    (ExitCode::SUCCESS, out)
}

/// Fallback when built without the `probes` feature (`::sim_probes::timing` is absent).
#[cfg(not(feature = "probes"))]
pub fn exec_bench(
    _path: Option<&Path>,
    _ticks: u64,
    _runs: usize,
    _rewind: u64,
    _actors: u32,
    format: OutputFormat,
) -> (ExitCode, String) {
    let msg = "kjk mod bench requires a build with the `probes` feature enabled";
    let hint = "build kjk with `cargo build --release -p launcher --bin kjk --features probes`";
    bench_error(format, ErrorCode::BadRequest, msg, Some(hint))
}

/// The error `message` of `kjk mod bench`, with a hint when the hint for a mod
/// with a mistake does not fit.
fn bench_error(
    format: OutputFormat,
    code: ErrorCode,
    message: &str,
    hint: Option<&str>,
) -> (ExitCode, String) {
    let out = match format {
        OutputFormat::Json => mod_reports::checked(json!({
            "schema_version": 1,
            "status": "error",
            "error": message,
            "error_code": code,
            "hint": hint,
        }))
        .to_string(),
        OutputFormat::Text => message.to_string(),
    };
    (ExitCode::from(2), out)
}

/// Parses `kjk mod ...` CLI arguments (used by `approved_tests` to verify flag aliases).
pub fn parse_mod_args(args: &[&str]) -> Result<ModCommand, String> {
    use clap::Parser;

    #[derive(Parser)]
    struct ModCli {
        #[command(subcommand)]
        cmd: ModCommand,
    }

    ModCli::try_parse_from(args)
        .map(|parsed| parsed.cmd)
        .map_err(|err| err.to_string())
}
