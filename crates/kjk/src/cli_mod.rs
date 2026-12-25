//! `kjk mod`: Tier-1 mod scaffolding (`new`), offline schema/rule/record/conflict
//! validation (`check`), and semantic virtual-vs-legacy parity diffs (`legacy-parity`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use fmt_odyssey::ResType;
use kjk_game::profile::LoadedProfile;
use record::{
    ModManifest, PowerShape, RecordId, RecordPatch, SaberStyle, collect_rec_files,
    mod_power_shapes, mod_saber_styles, parse_record_file, power_files, scan_static_conflicts,
    style_files, styles_allowed, validate_mod_id, validate_patch_offline,
};
use rules::RuleBook;
use serde_json::json;
use sim::combat::mod_powers::{self, Declared, Defined};
use vfs::kjkm::MAX_ENTRY_UNCOMPRESSED;
use vfs::profile::{LayerKind, Profile, ProfileLayer};
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Game};

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum ModTemplate {
    #[value(name = "tier1-rules")]
    Tier1Rules,
    #[value(name = "tier1-records")]
    Tier1Records,
    #[value(name = "tier1-hybrid")]
    Tier1Hybrid,
    #[value(name = "studio")]
    Studio,
    #[value(name = "vehicle")]
    Vehicle,
    #[value(name = "rover")]
    Rover,
    #[value(name = "mount")]
    Mount,
    #[value(name = "planet")]
    Planet,
    #[value(name = "ship")]
    Ship,
    #[value(name = "encounter")]
    Encounter,
    #[value(name = "script")]
    Script,
    #[value(name = "system")]
    System,
}

impl ModTemplate {
    pub fn as_str(self) -> &'static str {
        match self {
            ModTemplate::Tier1Rules => "tier1-rules",
            ModTemplate::Tier1Records => "tier1-records",
            ModTemplate::Tier1Hybrid => "tier1-hybrid",
            ModTemplate::Studio => "studio",
            ModTemplate::Vehicle => "vehicle",
            ModTemplate::Rover => "rover",
            ModTemplate::Mount => "mount",
            ModTemplate::Planet => "planet",
            ModTemplate::Ship => "ship",
            ModTemplate::Encounter => "encounter",
            ModTemplate::Script => "script",
            ModTemplate::System => "system",
        }
    }

    fn files(self) -> &'static [(&'static str, &'static str)] {
        match self {
            ModTemplate::Tier1Rules => &[
                (
                    "mod.toml",
                    include_str!("../templates/mod/tier1-rules/mod.toml"),
                ),
                (
                    "rules/balance.toml",
                    include_str!("../templates/mod/tier1-rules/rules/balance.toml"),
                ),
                (
                    "README.md",
                    include_str!("../templates/mod/tier1-rules/README.md"),
                ),
            ],
            ModTemplate::Tier1Records => &[
                (
                    "mod.toml",
                    include_str!("../templates/mod/tier1-records/mod.toml"),
                ),
                (
                    "records/spells.rec.toml",
                    include_str!("../templates/mod/tier1-records/records/spells.rec.toml"),
                ),
                (
                    "text/strings.toml",
                    include_str!("../templates/mod/tier1-records/text/strings.toml"),
                ),
                (
                    "README.md",
                    include_str!("../templates/mod/tier1-records/README.md"),
                ),
            ],
            ModTemplate::Tier1Hybrid => &[
                (
                    "mod.toml",
                    include_str!("../templates/mod/tier1-hybrid/mod.toml"),
                ),
                (
                    "rules/balance.toml",
                    include_str!("../templates/mod/tier1-hybrid/rules/balance.toml"),
                ),
                (
                    "records/spells.rec.toml",
                    include_str!("../templates/mod/tier1-hybrid/records/spells.rec.toml"),
                ),
                (
                    "text/strings.toml",
                    include_str!("../templates/mod/tier1-hybrid/text/strings.toml"),
                ),
                (
                    "README.md",
                    include_str!("../templates/mod/tier1-hybrid/README.md"),
                ),
            ],
            ModTemplate::Studio => &[
                ("mod.toml", include_str!("../templates/mod/studio/mod.toml")),
                (
                    "areas/example.toml",
                    include_str!("../templates/mod/studio/areas/example.toml"),
                ),
                (
                    "lighting/kinds.toml",
                    include_str!("../templates/mod/studio/lighting/kinds.toml"),
                ),
                (
                    "README.md",
                    include_str!("../templates/mod/studio/README.md"),
                ),
            ],
            ModTemplate::Rover => &[
                ("mod.toml", include_str!("../templates/mod/rover/mod.toml")),
                (
                    "records/rover.rec.toml",
                    include_str!("../templates/mod/rover/records/rover.rec.toml"),
                ),
                (
                    "records/handling.rec.toml",
                    include_str!("../templates/mod/rover/records/handling.rec.toml"),
                ),
                (
                    "README.md",
                    include_str!("../templates/mod/rover/README.md"),
                ),
            ],
            ModTemplate::Mount => &[
                ("mod.toml", include_str!("../templates/mod/mount/mod.toml")),
                (
                    "records/bantha.rec.toml",
                    include_str!("../templates/mod/mount/records/bantha.rec.toml"),
                ),
                (
                    "README.md",
                    include_str!("../templates/mod/mount/README.md"),
                ),
            ],
            ModTemplate::Planet => &[
                ("mod.toml", include_str!("../templates/mod/planet/mod.toml")),
                (
                    "records/system.rec.toml",
                    include_str!("../templates/mod/planet/records/system.rec.toml"),
                ),
                (
                    "records/landing.rec.toml",
                    include_str!("../templates/mod/planet/records/landing.rec.toml"),
                ),
                (
                    "README.md",
                    include_str!("../templates/mod/planet/README.md"),
                ),
            ],
            ModTemplate::Ship => &[
                ("mod.toml", include_str!("../templates/mod/ship/mod.toml")),
                (
                    "records/ship.rec.toml",
                    include_str!("../templates/mod/ship/records/ship.rec.toml"),
                ),
                (
                    "records/parts.rec.toml",
                    include_str!("../templates/mod/ship/records/parts.rec.toml"),
                ),
                (
                    "records/handling.rec.toml",
                    include_str!("../templates/mod/ship/records/handling.rec.toml"),
                ),
                ("README.md", include_str!("../templates/mod/ship/README.md")),
            ],
            ModTemplate::Encounter => &[
                (
                    "mod.toml",
                    include_str!("../templates/mod/encounter/mod.toml"),
                ),
                (
                    "records/fight.rec.toml",
                    include_str!("../templates/mod/encounter/records/fight.rec.toml"),
                ),
                (
                    "records/fighter.rec.toml",
                    include_str!("../templates/mod/encounter/records/fighter.rec.toml"),
                ),
                (
                    "README.md",
                    include_str!("../templates/mod/encounter/README.md"),
                ),
            ],
            ModTemplate::Script => &[
                ("mod.toml", include_str!("../templates/mod/script/mod.toml")),
                (
                    "scripts/main.rhai",
                    include_str!("../templates/mod/script/scripts/main.rhai"),
                ),
                (
                    "README.md",
                    include_str!("../templates/mod/script/README.md"),
                ),
            ],
            // The module's crate comes with a copy of `mod_abi`, so that it can be built
            // anywhere and without a network.
            ModTemplate::System => &[
                ("mod.toml", include_str!("../templates/mod/system/mod.toml")),
                (
                    "README.md",
                    include_str!("../templates/mod/system/README.md"),
                ),
                (
                    "wasm/Cargo.toml",
                    include_str!("../templates/mod/system/wasm/Cargo.toml"),
                ),
                (
                    "wasm/Cargo.lock",
                    include_str!("../templates/mod/system/wasm/Cargo.lock"),
                ),
                (
                    "wasm/src/lib.rs",
                    include_str!("../templates/mod/system/wasm/src/lib.rs"),
                ),
                (
                    "wasm/.cargo/config.toml",
                    include_str!("../../../samples/mods/dynamic-economy/wasm/.cargo/config.toml"),
                ),
                (
                    "wasm/rust-toolchain.toml",
                    include_str!("../../../samples/mods/dynamic-economy/wasm/rust-toolchain.toml"),
                ),
                (
                    "wasm/mod_abi/Cargo.toml",
                    include_str!("../../mod_abi/Cargo.toml"),
                ),
                (
                    "wasm/mod_abi/src/lib.rs",
                    include_str!("../../mod_abi/src/lib.rs"),
                ),
                (
                    "wasm/mod_abi/src/campaign.rs",
                    include_str!("../../mod_abi/src/campaign.rs"),
                ),
                (
                    "wasm/mod_abi/src/interop.rs",
                    include_str!("../../mod_abi/src/interop.rs"),
                ),
                (
                    "wasm/mod_abi/src/sim_v7.rs",
                    include_str!("../../mod_abi/src/sim_v7.rs"),
                ),
                (
                    "wasm/mod_abi/src/pilots.rs",
                    include_str!("../../mod_abi/src/pilots.rs"),
                ),
                (
                    "wasm/mod_abi/src/providers.rs",
                    include_str!("../../mod_abi/src/providers.rs"),
                ),
                (
                    "wasm/mod_abi/src/space.rs",
                    include_str!("../../mod_abi/src/space.rs"),
                ),
                (
                    "wasm/mod_abi/src/vehicle.rs",
                    include_str!("../../mod_abi/src/vehicle.rs"),
                ),
                (
                    "wasm/mod_abi/src/view.rs",
                    include_str!("../../mod_abi/src/view.rs"),
                ),
                (
                    "wasm/mod_abi/src/view_vehicle.rs",
                    include_str!("../../mod_abi/src/view_vehicle.rs"),
                ),
                (
                    "wasm/mod_abi/src/wasm.rs",
                    include_str!("../../mod_abi/src/wasm.rs"),
                ),
            ],
            ModTemplate::Vehicle => &[
                (
                    "mod.toml",
                    include_str!("../templates/mod/vehicle/mod.toml"),
                ),
                (
                    "records/speeder.rec.toml",
                    include_str!("../templates/mod/vehicle/records/speeder.rec.toml"),
                ),
                (
                    "records/handling.rec.toml",
                    include_str!("../templates/mod/vehicle/records/handling.rec.toml"),
                ),
                (
                    "README.md",
                    include_str!("../templates/mod/vehicle/README.md"),
                ),
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum OutputFormat {
    Text,
    Json,
}

#[derive(clap::Subcommand)]
pub enum ModCommand {
    /// Scaffold a clean Tier-1 starter mod (`engine_api = "0.1"`).
    New {
        /// Target folder for the new mod (must not already contain files).
        dir: PathBuf,
        /// Starter template (`tier1-rules`, `tier1-records`, `tier1-hybrid`, `studio`, `vehicle`, `rover`, `mount`, `planet`, `ship`, `encounter`, `script`, `system`).
        #[arg(long, value_enum)]
        template: ModTemplate,
        /// Target game key (`k1`, `tsl`, or `ja`).
        #[arg(long, default_value = "k1")]
        game: String,
        /// Optional mod id (`[a-z0-9._-]`); defaults to sanitized folder name.
        #[arg(long)]
        id: Option<String>,
        /// Optional display name; defaults to mod id.
        #[arg(long)]
        name: Option<String>,
    },
    /// Validate a Tier-1 mod folder (`mod.toml`) or staging profile (`profiles/*.toml`).
    Check {
        /// Path to a mod folder, `mod.toml`, or staging profile `.toml`.
        path: PathBuf,
        /// Output format (`text` or `json`).
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
        /// Shorthand for `--format json`.
        #[arg(long = "json", conflicts_with = "format")]
        json: bool,
        /// Treat record field conflicts and mod capability warnings as errors (exit 2).
        #[arg(long)]
        strict: bool,
    },
    /// Build a mod's WASM module from the Rust crate in its `wasm/` folder
    /// (and/or `view_wasm/` for hybrid mods) and copy it to the manifest path.
    Build {
        /// The mod's folder.
        dir: PathBuf,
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
    /// Write the schema of the records of vehicles and star systems, from which an
    /// editor shows the fields of a record and marks mistakes.
    Schemas {
        /// The folder to write it into, such as the mod's folder.
        dir: PathBuf,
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
        #[arg(long)]
        verify_determinism: bool,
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
    /// Pack a mod folder into a canonical `KJKM` v1 `.kjkmod` archive (optionally signing it).
    Pack {
        /// Mod folder containing `mod.toml`.
        dir: PathBuf,
        /// Output `.kjkmod` file path (defaults to `<parent>/<id>-<version>.kjkmod`).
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
}

pub(crate) fn run(cmd: ModCommand) -> ExitCode {
    let (code, is_json, output) = match cmd {
        ModCommand::New {
            dir,
            template,
            game,
            id,
            name,
        } => {
            let (code, text) = exec_new(&dir, template, &game, id.as_deref(), name.as_deref());
            (code, false, text)
        }
        ModCommand::Check {
            path,
            format,
            json,
            strict,
        } => {
            let effective = if json { OutputFormat::Json } else { format };
            let (code, text) = exec_check(&path, effective, strict);
            (code, effective == OutputFormat::Json, text)
        }
        ModCommand::Build { dir } => match crate::cli_mod_wasm::build(&dir) {
            Ok(text) => (ExitCode::SUCCESS, false, text),
            Err(text) => (ExitCode::from(2), false, text),
        },
        ModCommand::Drive {
            dir,
            vehicle,
            msec,
            format,
            json,
        } => {
            let json = json || format == OutputFormat::Json;
            match crate::cli_mod_drive::run(dir.as_deref(), vehicle.as_deref(), msec, json) {
                Ok(text) => (ExitCode::SUCCESS, json, text),
                Err(text) => (ExitCode::from(2), false, text),
            }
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
            match crate::cli_mod_fight::run(&dir, fight.as_deref(), runs, seconds, json) {
                Ok(text) => (ExitCode::SUCCESS, json, text),
                Err(text) => (ExitCode::from(2), false, text),
            }
        }
        ModCommand::Schemas { dir } => match crate::cli_mod_records::write_schemas(&dir) {
            Ok(text) => (ExitCode::SUCCESS, false, text),
            Err(text) => (ExitCode::from(2), false, text),
        },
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
        } => {
            let effective = if json { OutputFormat::Json } else { format };
            let (code, text) = crate::cli_mod_pkg::exec_pack(
                &dir,
                out.as_deref(),
                compression,
                key.as_deref(),
                effective,
            );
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

    if is_json || code == ExitCode::SUCCESS {
        outln!("{output}");
    } else {
        eprintln!("{output}");
    }
    code
}

/// Scaffolds a Tier-1 starter mod into `dir` cleanly without touching any game install.
pub fn exec_new(
    dir: &Path,
    template: ModTemplate,
    game_raw: &str,
    id_override: Option<&str>,
    name_override: Option<&str>,
) -> (ExitCode, String) {
    let Some(game) = Game::from_key(game_raw.trim()) else {
        return (
            ExitCode::from(2),
            format!("invalid --game {game_raw:?}: expected `k1`, `tsl`, or `ja`"),
        );
    };
    if game == Game::JediAcademy
        && matches!(
            template,
            ModTemplate::Tier1Records
                | ModTemplate::Tier1Hybrid
                | ModTemplate::Studio
                | ModTemplate::Vehicle
                | ModTemplate::Rover
                | ModTemplate::Mount
                | ModTemplate::Planet
                | ModTemplate::Ship
                | ModTemplate::Encounter
                | ModTemplate::Script
                | ModTemplate::System
        )
    {
        return (
            ExitCode::from(2),
            format!(
                "template `{}` is not supported for Jedi Academy (`ja`); only `tier1-rules` supports `--game ja`",
                template.as_str()
            ),
        );
    }

    let derived_id = match id_override {
        Some(raw) => raw.to_string(),
        None => {
            let base = dir
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("kjk_sample_mod");
            sanitize_mod_id(base)
        }
    };
    let id = match validate_mod_id(&derived_id) {
        Ok(valid) => valid,
        Err(err) => return (ExitCode::from(2), format!("invalid --id: {err}")),
    };
    // The ids of the records of a mod start with its own id. Those of the records of a
    // game start with the short name of the game.
    if vfs::Game::from_key(&id).is_some() {
        return (
            ExitCode::from(2),
            format!("`{id}` is the short name of a game. Give the mod another name with --id"),
        );
    }
    let display_name = name_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(id.as_str())
        .to_string();

    if dir.exists() {
        if !dir.is_dir() {
            return (
                ExitCode::from(2),
                format!(
                    "target path {} exists and is not a directory",
                    dir.display()
                ),
            );
        }
        match fs::read_dir(dir) {
            Ok(mut entries) => {
                if entries.next().is_some() {
                    return (
                        ExitCode::from(2),
                        format!("target directory {} already contains files", dir.display()),
                    );
                }
            }
            Err(err) => {
                return (
                    ExitCode::from(2),
                    format!("reading target directory {}: {err}", dir.display()),
                );
            }
        }
    }

    let toml_id = toml_escape_basic(&id);
    let toml_name = toml_escape_basic(&display_name);
    let toml_game = toml_escape_basic(game.key());
    // The planet of the template starts with an area, a model and a picture of the
    // game.
    let (area, model, icon) = match game {
        Game::Kotor2 => ("402dxn", "planet_04", "gal_dxun_2"),
        _ => ("tat_m18aa", "planet_05", "lbl_imana"),
    };
    // Only the first game has the model of a small ship.
    let ship = match game {
        Game::Kotor1 => "model = \"mgf_sithfighter\"",
        _ => "# model = \"my_model\"",
    };

    // The turret fights of each game, the model of the fighters in them, and how to
    // start one of them.
    let (fights, fighter, start) = match game {
        Game::Kotor2 => (
            "\"421dxn\", \"505ond\"",
            "model = \"421dxn_14\"\nmodel_at = [-1.5, 0.0, 0.4]",
            "kjk --profile PROFILE play --stage 421dxn",
        ),
        _ => (
            "\"m12ab\"",
            "model = \"mgf_sithfighter\"\nmodel_at = [-1.75, 0.0, 0.4]",
            "kjk --profile PROFILE play --stage m12ab --global K_KOTOR_MASTER=10",
        ),
    };

    let mut written = Vec::new();
    for &(rel, raw_content) in template.files() {
        let rendered = if rel.ends_with(".toml") {
            raw_content
                .replace("{{ID}}", &toml_id)
                .replace("{{NAME}}", &toml_name)
                .replace("{{GAME}}", &toml_game)
                .replace("{{PLANET_AREA}}", area)
                .replace("{{PLANET_MODEL}}", model)
                .replace("{{PLANET_ICON}}", icon)
                .replace("{{SHIP_MODEL}}", ship)
                .replace("{{FIGHT_MODULES}}", fights)
                .replace("{{FIGHTER_MODEL}}", fighter)
        } else {
            raw_content
                .replace("{{ID}}", &id)
                .replace("{{NAME}}", &display_name)
                .replace("{{GAME}}", game.key())
                .replace("{{FIGHT_COMMAND}}", start)
        };
        let dst = dir.join(rel);
        if let Some(parent) = dst.parent()
            && let Err(err) = fs::create_dir_all(parent)
        {
            return (
                ExitCode::from(2),
                format!("creating {}: {err}", parent.display()),
            );
        }
        if let Err(err) = fs::write(&dst, rendered) {
            return (
                ExitCode::from(2),
                format!("writing {}: {err}", dst.display()),
            );
        }
        written.push(rel);
    }

    (
        ExitCode::SUCCESS,
        format!(
            "created {} ({}, game {}, id {}) with {} file(s) at {}",
            template.as_str(),
            display_name,
            game.key(),
            id,
            written.len(),
            dir.display()
        ),
    )
}

/// Validates a Tier-1 mod directory/`mod.toml` or staging profile `.toml`.
pub fn exec_check(path: &Path, format: OutputFormat, strict: bool) -> (ExitCode, String) {
    let discovery = kjk_game::discover();
    exec_check_with_discovery(path, format, strict, &discovery)
}

/// Like [`exec_check`], using an explicit [`vfs::Discovery`] to locate game
/// installs for stock texture comparisons.
pub fn exec_check_with_discovery(
    path: &Path,
    format: OutputFormat,
    strict: bool,
    discovery: &vfs::Discovery,
) -> (ExitCode, String) {
    if !path.exists() {
        return check_error(
            path,
            "unknown",
            format,
            &format!("path does not exist: {}", path.display()),
        );
    }

    let is_mod_toml = path.is_file()
        && path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("mod.toml"));

    if path.is_dir() || is_mod_toml {
        let mod_dir = if is_mod_toml {
            path.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."))
        } else {
            path
        };
        check_single_mod(path, mod_dir, format, strict, discovery)
    } else {
        check_profile(path, format, strict, discovery)
    }
}

fn check_single_mod(
    display_path: &Path,
    mod_dir: &Path,
    format: OutputFormat,
    strict: bool,
    discovery: &vfs::Discovery,
) -> (ExitCode, String) {
    let manifest_path = mod_dir.join("mod.toml");
    let manifest = match ModManifest::from_file(&manifest_path) {
        Ok(m) => m,
        Err(err) => return check_error(display_path, "mod", format, &err),
    };
    let source = record::ModSource::Dir(mod_dir.to_path_buf());
    let level = match record::check_level_files(&manifest, &source) {
        Ok(level) => level,
        Err(err) => return check_error(display_path, "mod", format, &err),
    };

    let mut book = RuleBook::defaults();
    let mut warnings = Vec::new();
    if level.files > 0
        && let Err(err) = area_links_checked(&[(&manifest, mod_dir)], &mut warnings)
    {
        return check_error(display_path, "mod", format, &err);
    }

    let (rule_files, rule_changes) = match validate_mod_rules(mod_dir, &manifest.id, &mut book) {
        Ok(res) => res,
        Err(err) => return check_error(display_path, "mod", format, &err),
    };

    let records_dir = mod_dir.join("records");
    let rec_files = if records_dir.is_dir() {
        match collect_rec_files(&records_dir, &records_dir) {
            Ok(files) => files,
            Err(err) => return check_error(display_path, "mod", format, &err.to_string()),
        }
    } else {
        Vec::new()
    };
    if manifest.game == Game::JediAcademy && !rec_files.is_empty() {
        return check_error(
            display_path,
            "mod",
            format,
            "Jedi Academy (`ja`) mods do not support `records/*.rec.toml` patches; only `rules/*.toml` overlays are supported",
        );
    }
    let mut record_count = 0usize;
    let mut spell_labels = BTreeSet::new();
    let mut all_patches = Vec::new();
    for (rel, full) in &rec_files {
        let display = format!("{}/records/{rel}", manifest.id);
        let patches = match parse_record_file(full, &display) {
            Ok(p) => p,
            Err(err) => return check_error(display_path, "mod", format, &err),
        };
        for p in &patches {
            if let Some(game) = p.record.game().filter(|game| *game != manifest.game) {
                return check_error(
                    display_path,
                    "mod",
                    format,
                    &format!(
                        "{display}: record {} targets game {}, expected {}",
                        p.record,
                        game.key(),
                        manifest.game.key()
                    ),
                );
            }
            if let Err(err) = validate_patch_offline(p) {
                return check_error(display_path, "mod", format, &err);
            }
        }
        spell_labels.extend(patches.iter().filter_map(|p| spells_label(&p.record)));
        record_count += patches.len();
        all_patches.extend(patches.into_iter().map(|p| (manifest.id.clone(), p)));
    }

    let mods = [(&manifest, mod_dir)];
    let unseen = |_: &str| Defined::Unseen;
    let power_count = match powers_checked(manifest.game, &mods, &spell_labels, &unseen) {
        Ok((count, found)) => {
            warnings.extend(found);
            count
        }
        Err(err) => return check_error(display_path, "mod", format, &err),
    };
    let style_count = match styles_checked(&mods) {
        Ok((count, found)) => {
            warnings.extend(found);
            count
        }
        Err(err) => return check_error(display_path, "mod", format, &err),
    };
    let wasm_hooks = match crate::cli_mod_wasm::mods_checked(&mods, &book) {
        Ok(hooks) => hooks,
        Err(err) => return check_error(display_path, "mod", format, &err),
    };
    let script_hooks = match crate::cli_mod_wasm::scripts_checked(&mods, &mut warnings) {
        Ok(hooks) => hooks,
        Err(err) => return check_error(display_path, "mod", format, &err),
    };
    let is_whole = manifest.requires_mods.is_empty()
        && (manifest.requires_interfaces.iter())
            .all(|of| record::ENGINE_INTERFACES.contains(&of.as_str()));
    let campaigns = crate::cli_mod_wasm::campaigns_checked(&mods, &book, is_whole, &mut warnings);
    if let Err(err) = campaigns {
        return check_error(display_path, "mod", format, &err);
    }
    let view_wasm_modules =
        match crate::cli_mod_wasm::view_mods_checked(&mods, false, &mut warnings) {
            Ok(modules) => modules,
            Err(err) => return check_error(display_path, "mod", format, &err),
        };
    let ui_layouts = match ui_assets_checked(&mods, &mut warnings) {
        Ok(count) => count,
        Err(err) => return check_error(display_path, "mod", format, &err),
    };
    if let Err(err) = inputs_checked(&mods, &spell_labels, &unseen) {
        return check_error(display_path, "mod", format, &err);
    }
    let (text_count, foreign_text) = match text_checked(manifest.game, &mods, &all_patches, true) {
        Ok((count, found)) => {
            let foreign = !found.is_empty();
            warnings.extend(found);
            (count, foreign)
        }
        Err(err) => return check_error(display_path, "mod", format, &err),
    };
    let named = match crate::cli_mod_records::files(&mods) {
        Ok(files) => files,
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
    match crate::cli_mod_records::check(manifest.game, &all_patches, named, own) {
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
        false => scripts_checked(&profile, None, &solved, &all_patches),
    };
    let scripts = match scripts {
        Ok(scripts) => {
            warnings.extend(scripts.warnings.iter().cloned());
            scripts
        }
        Err(err) => return check_error(display_path, "mod", format, &err),
    };

    if manifest.capabilities.rules && rule_files.is_empty() {
        warnings.push("`capabilities.rules = true` but no `rules/*.toml` files found".to_string());
    }
    if manifest.capabilities.records && rec_files.is_empty() {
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
    let mut skipped_checks = Vec::new();
    if scripts.compiled.is_none() {
        skipped_checks.push(scripts.said(manifest.game));
    }
    if ja_check.checked.is_none()
        && let Some(line) = ja_check.said()
    {
        skipped_checks.push(line);
    }
    if map_check.kotor_checked.is_none()
        && let Some(line) = map_check.said(manifest.game)
    {
        skipped_checks.push(line);
    }

    let ok = !strict || warnings.is_empty();
    let code = if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    };

    let sim_impact =
        record::classify_mod_sim_impact_with_stock(&manifest, mod_dir, None, None, stock.as_ref());
    let impact_label = match sim_impact {
        record::ModSimImpact::SimAffecting => "sim-affecting",
        record::ModSimImpact::ClientOnly => "client-only",
    };
    let ja_clause = ja_check
        .said()
        .map_or_else(String::new, |line| format!(", {line}"));
    let map_clause = map_check
        .said(manifest.game)
        .map_or_else(String::new, |line| format!(", {line}"));

    let out = match format {
        OutputFormat::Json => json!({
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
            "record_files": rec_files.iter().map(|(r, _)| r).collect::<Vec<_>>(),
            "record_patches": record_count,
            "power_shapes": power_count,
            "saber_styles": style_count,
            "wasm_hooks": wasm_hooks,
            "script_hooks": script_hooks,
            "view_wasm_modules": view_wasm_modules,
            "ui_layouts": ui_layouts,
            "text_lines": text_count,
            "level_files": level.files,
            "level_capabilities": level.needs.iter().map(|need| need.key()).collect::<Vec<_>>(),
            "ja_assets_checked": ja_check.checked,
            "kotor_map_rooms_checked": map_check.kotor_checked,
            "skipped_checks": skipped_checks,
            "scripts_compiled": scripts.compiled,
            "warnings": warnings,
        })
        .to_string(),
        OutputFormat::Text => format!(
            "{}: mod {} v{} ({}, tier {}, api {}, {}): {} rule override(s) in {} file(s), {} record patch(es) in {} file(s), {} power shape(s), {} lightsaber style(s), {} WASM hook(s){}, {} text line(s), {} level file(s){}{}, {}, {} warning(s)",
            if ok { "ok" } else { "error" },
            manifest.id,
            manifest.version,
            manifest.game.key(),
            manifest.tier,
            manifest.engine_api,
            impact_label,
            rule_changes,
            rule_files.len(),
            record_count,
            rec_files.len(),
            power_count,
            style_count,
            wasm_hooks.len(),
            script_clause(&script_hooks),
            text_count,
            level.files,
            ja_clause,
            map_clause,
            scripts.said(manifest.game),
            warnings.len(),
        ),
    };
    let out = match (format, warnings.is_empty()) {
        (OutputFormat::Text, false) => format!("{out}\n{}", warning_lines(&warnings)),
        _ => out,
    };
    (code, out)
}

/// What the check says about the functions of the mods' own scripts. It is empty when no mod
/// has a script.
fn script_clause(hooks: &[String]) -> String {
    match hooks.len() {
        0 => String::new(),
        count => format!(", {count} script function(s)"),
    }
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

/// One line for each warning, for the text output.
fn warning_lines(warnings: &[String]) -> String {
    let lines: Vec<String> = warnings
        .iter()
        .map(|warning| format!("warning: {warning}"))
        .collect();
    lines.join("\n")
}

/// Checks the power shapes (`powers/*.toml`) of `mods`, each a manifest and
/// its folder, in load order, for the game `game`. `defined` holds the
/// `spells.2da` labels the mods' records define, in upper case. `table`
/// says whether a label no record defines is a row of the profile's
/// `spells.2da` (`mod_powers::Defined`). Returns how many shapes there are
/// and the warnings, or the first error. A level outside 1 to 3 is refused
/// when the file is read, and `sim::combat::mod_powers::check` judges the
/// rest.
fn powers_checked(
    game: Game,
    mods: &[(&ModManifest, &Path)],
    defined: &BTreeSet<String>,
    table: &dyn Fn(&str) -> Defined,
) -> Result<(usize, Vec<String>), String> {
    let mut warnings = Vec::new();
    let mut shapes: Vec<PowerShape> = Vec::new();
    for (manifest, dir) in mods {
        let files = power_files(dir)?;
        let declared = mod_power_shapes(dir, &manifest.id)?;
        let claimed = manifest.capabilities.powers;
        warnings.extend(capability_mismatch(&manifest.id, "powers", claimed, &files));
        shapes.extend(declared);
    }
    let entries: Vec<Declared> = shapes
        .iter()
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
    warnings.extend(mod_powers::check(
        game == Game::JediAcademy,
        &entries,
        &defined,
    )?);
    Ok((shapes.len(), warnings))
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

/// Checks the lightsaber styles (`styles/*.toml`) of `mods`, each a
/// manifest and its folder, in load order. Returns how many styles there
/// are and the warnings, or the first error. A file whose form is wrong is
/// an error (`record::parse_style_toml`), and so is a style file on a mod
/// for Jedi Academy (`record::styles_allowed`). Two declarations of one style ID
/// are a warning: the later mod in the load order wins. Where this machine
/// has Movie Duels' skeletons (`stance_sets::offered_folders`), a skeleton
/// that names none of them is a warning, because the style then takes
/// effect for no character. Without Movie Duels the skeleton is not
/// checked.
fn styles_checked(mods: &[(&ModManifest, &Path)]) -> Result<(usize, Vec<String>), String> {
    let mut warnings = Vec::new();
    let mut styles: Vec<SaberStyle> = Vec::new();
    for (manifest, dir) in mods {
        let files = style_files(dir)?;
        styles_allowed(manifest, &files)?;
        let declared = mod_saber_styles(dir, &manifest.id)?;
        let claimed = manifest.capabilities.styles;
        warnings.extend(capability_mismatch(&manifest.id, "styles", claimed, &files));
        styles.extend(declared);
    }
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
    Ok((styles.len(), warnings))
}

fn check_profile(
    path: &Path,
    format: OutputFormat,
    strict: bool,
    discovery: &vfs::Discovery,
) -> (ExitCode, String) {
    let loaded = match LoadedProfile::from_file(path) {
        Ok(loaded) => loaded,
        Err(err) => return check_error(path, "profile", format, &err),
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

    let (record_files_total, record_patches_total, conflicts) =
        match scan_static_conflicts(loaded.profile.game, &loaded.solved_mods) {
            Ok(res) => res,
            Err(err) => return check_error(path, "profile", format, &err),
        };
    if loaded.profile.game == Game::JediAcademy && record_files_total > 0 {
        return check_error(
            path,
            "profile",
            format,
            "Jedi Academy (`ja`) profiles do not support `records/*.rec.toml` patches",
        );
    }
    let mods: Vec<(&ModManifest, &Path)> = loaded
        .solved_mods
        .iter()
        .map(|solved| (&solved.manifest, solved.root.as_path()))
        .collect();
    let patches = match mods_patches(&mods) {
        Ok(patches) => patches,
        Err(err) => return check_error(path, "profile", format, &err),
    };
    let defined: BTreeSet<String> = patches
        .iter()
        .filter_map(|(_, patch)| spells_label(&patch.record))
        .collect();
    let table = profile_table(&loaded);
    let game = loaded.profile.game;
    let (power_count, mut warnings) = match powers_checked(game, &mods, &defined, &table) {
        Ok(found) => found,
        Err(err) => return check_error(path, "profile", format, &err),
    };
    let style_count = match styles_checked(&mods) {
        Ok((count, found)) => {
            warnings.extend(found);
            count
        }
        Err(err) => return check_error(path, "profile", format, &err),
    };
    let wasm_hooks = match crate::cli_mod_wasm::mods_checked(&mods, &loaded.rules) {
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
    let view_wasm_modules = match crate::cli_mod_wasm::view_mods_checked(&mods, true, &mut warnings)
    {
        Ok(modules) => modules,
        Err(err) => return check_error(path, "profile", format, &err),
    };
    let ui_layouts = match ui_assets_checked(&mods, &mut warnings) {
        Ok(count) => count,
        Err(err) => return check_error(path, "profile", format, &err),
    };
    if let Err(err) = inputs_checked(&mods, &defined, &table) {
        return check_error(path, "profile", format, &err);
    }
    let text_count = match text_checked(game, &mods, &patches, false) {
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
    match named.and_then(|files| crate::cli_mod_records::check(game, &patches, files, own)) {
        Ok(found) => warnings.extend(found),
        Err(err) => return check_error(path, "profile", format, &err),
    }
    let scripts = match scripts_checked(
        &loaded.profile,
        Some(&loaded.base_dir),
        &loaded.solved_mods,
        &patches,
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
    let mut skipped_checks = Vec::new();
    if scripts.compiled.is_none() {
        skipped_checks.push(scripts.said(loaded.profile.game));
    }
    if ja_check.checked.is_none()
        && let Some(line) = ja_check.said()
    {
        skipped_checks.push(line);
    }
    if map_check.kotor_checked.is_none()
        && let Some(line) = map_check.said(loaded.profile.game)
    {
        skipped_checks.push(line);
    }

    let ok = !strict || (conflicts.is_empty() && warnings.is_empty());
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
    let ja_clause = ja_check
        .said()
        .map_or_else(String::new, |line| format!(", {line}"));
    let map_clause = map_check
        .said(loaded.profile.game)
        .map_or_else(String::new, |line| format!(", {line}"));
    let out = match format {
        OutputFormat::Json => json!({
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
            "power_shapes": power_count,
            "saber_styles": style_count,
            "wasm_hooks": wasm_hooks,
            "script_hooks": script_hooks,
            "view_wasm_modules": view_wasm_modules,
            "ui_layouts": ui_layouts,
            "text_lines": text_count,
            "level_files": level_files,
            "level_changes": level_changes,
            "ja_assets_checked": ja_check.checked,
            "kotor_map_rooms_checked": map_check.kotor_checked,
            "skipped_checks": skipped_checks,
            "scripts_compiled": scripts.compiled,
            "warnings": warnings,
            "edition": format!("{:016x}", loaded.rules.edition()),
        })
        .to_string(),
        OutputFormat::Text => format!(
            "{}: profile {} ({}): {} layer(s), {} solved mod(s), {} rule override(s), {} record patch(es), {} field conflict(s), {} power shape(s), {} lightsaber style(s), {} WASM hook(s){}, {} text line(s), {} level file(s), {} level replacement(s){}{}, {}, {} warning(s)",
            if ok { "ok" } else { "error" },
            loaded.profile.name,
            loaded.profile.game.key(),
            loaded.profile.layers.len(),
            solved_ids.len(),
            loaded.applied_rule_count,
            record_patches_total,
            conflicts.len(),
            power_count,
            style_count,
            wasm_hooks.len(),
            script_clause(&script_hooks),
            text_count,
            level_files,
            level_changes.len(),
            ja_clause,
            map_clause,
            scripts.said(loaded.profile.game),
            warnings.len(),
        ),
    };
    let mut out = out;
    if matches!(format, OutputFormat::Text) {
        if !level_changes.is_empty() {
            let lines: Vec<String> = level_changes.iter().map(ToString::to_string).collect();
            out = format!("{out}\n{}", lines.join("\n"));
        }
        for conflict in &conflicts {
            out = format!("{out}\n{conflict}");
        }
        if !warnings.is_empty() {
            out = format!("{out}\n{}", warning_lines(&warnings));
        }
    }
    (code, out)
}

/// Validates `ui/tokens.json` and `ui/*.toml` layout files across `mods`
/// (Phase 3.5), layering tokens in profile order and verifying every layout
/// file parses cleanly against the active token table.
fn ui_assets_checked(
    mods: &[(&ModManifest, &Path)],
    warnings: &mut Vec<String>,
) -> Result<usize, String> {
    let mut tokens = ui::tokens::UiTokens::embedded().as_ref().clone();
    let mut owners = BTreeMap::new();
    let mut diags = Vec::new();
    // Each mod's source and every file under its `ui/` folder, read once
    // from a mod folder and a packed mod alike.
    let sources = mods
        .iter()
        .map(|&(manifest, dir)| {
            let source = record::ModSource::open(dir)?;
            let files = source.names("ui", "", true)?;
            Ok((manifest, source, files))
        })
        .collect::<Result<Vec<_>, String>>()?;
    for (manifest, source, files) in &sources {
        let tokens_file = files
            .iter()
            .find(|rel| rel.eq_ignore_ascii_case("ui/tokens.json"));
        if let Some(rel) = tokens_file {
            let json = source
                .read_to_string(rel, MAX_ENTRY_UNCOMPRESSED as u64)
                .map_err(|e| format!("{}: read ui/tokens.json: {e}", manifest.id))?;
            tokens
                .apply_override_json(&manifest.id, &json, &mut owners, &mut diags)
                .map_err(|e| format!("{}: ui/tokens.json: {e}", manifest.id))?;
        }
    }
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
        for (rel, file_name) in layouts {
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
            ui::layout_files::parse(&label, &text, &layout_tokens)?;
            layout_count += 1;
        }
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
    Ok(layout_count)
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

/// Every record patch of `mods` (each a manifest and its folder or packed
/// archive), with the ID of its mod, in load order.
fn mods_patches(mods: &[(&ModManifest, &Path)]) -> Result<Vec<(String, RecordPatch)>, String> {
    let mut patches = Vec::new();
    for (manifest, root) in mods {
        for (rel, text) in record::mod_record_files(root)? {
            let parsed = record::parse_record_toml(&text, &format!("{}/{rel}", manifest.id))?;
            patches.extend(parsed.into_iter().map(|p| (manifest.id.clone(), p)));
        }
    }
    Ok(patches)
}

/// Checks the text files (`text/*.toml`) of `mods`, each a manifest and its
/// folder, for the game `game`, and the text keys that `patches` name.
/// Returns how many lines the mods add and the warnings, or the first error.
///
/// An error is a text file that does not read, a text file of a Jedi
/// Academy mod, and a text key of a mod's own ID whose line its text files
/// do not define. A text key of another mod's ID that no mod checked here
/// defines is an error in a profile and a warning for one mod alone,
/// because another mod of a profile may define it.
fn text_checked(
    game: Game,
    mods: &[(&ModManifest, &Path)],
    patches: &[(String, RecordPatch)],
    alone: bool,
) -> Result<(usize, Vec<String>), String> {
    let mut defined = BTreeSet::new();
    for (manifest, dir) in mods {
        if game == Game::JediAcademy && !record::text_files(dir)?.is_empty() {
            return Err(format!(
                "{}: Jedi Academy (`ja`) mods cannot add talk-table lines, so `text/*.toml` files are refused",
                manifest.id
            ));
        }
        for line in record::mod_text_lines(dir, &manifest.id)? {
            defined.insert((line.by, line.key));
        }
    }
    let mut warnings = Vec::new();
    for (by, patch) in patches {
        for (id, key) in record::patch_text_keys(patch) {
            if defined.contains(&(id.clone(), key.clone())) {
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

    /// The check's result for the summary line.
    fn said(&self, game: Game) -> String {
        match self.compiled {
            Some(count) => format!("{count} script(s) compiled"),
            None => format!(
                "scripts not compiled, because {}",
                self.not_compiled.replace("{game}", game.key())
            ),
        }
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

    fn said(&self) -> Option<String> {
        match self.checked {
            Some(0) => None,
            Some(count) => Some(format!("{count} Jedi Academy asset(s) checked")),
            None => Some(format!(
                "Jedi Academy asset checks skipped, because {}",
                self.not_checked
            )),
        }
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

    fn said(&self, game: Game) -> Option<String> {
        match self.kotor_checked {
            Some(0) => None,
            Some(count) => Some(format!("{count} KOTOR map room(s) checked")),
            None => Some(format!(
                "KOTOR map room checks skipped, because {}",
                self.not_checked.replace("{game}", game.key())
            )),
        }
    }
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
            let parent = root.parent();
            for req_id in &manifest.requires_mods {
                let found_req = parent.and_then(|dir| find_sibling_mod(dir, req_id));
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
    let discovery = kjk_game::discover();
    let Some(found) = discovery.get(game) else {
        return Ok(ScriptCheck::skipped("no {game} install was found"));
    };
    let install = kjk_game::installs::open(&discovery, game)?;
    let mount =
        vfs::profile::ProfileMount::stage(profile.clone(), base_dir, &found.data_root, None)
            .map_err(|err| err.to_string())?;
    let base = Resolver::base_with_profile(game, &install.index, TextureQuality::High, &mount)
        .map_err(|err| err.to_string())?;
    let db = record::RecordDB::build(game, &install.index, &base, mods)
        .map_err(|err| err.to_string())?;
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
        OutputFormat::Json => json!({
            "status": if ok { "ok" } else { "mismatch" },
            "source": source.to_string_lossy(),
            "against": against.to_string_lossy(),
            "only_source": only_source,
            "files_checked": files_checked,
            "differences": differences,
        })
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
    let out = match format {
        OutputFormat::Json => json!({
            "status": "error",
            "kind": kind,
            "path": path.to_string_lossy(),
            "error": err,
        })
        .to_string(),
        OutputFormat::Text => err.to_string(),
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
        OutputFormat::Json => json!({
            "status": "error",
            "source": source.to_string_lossy(),
            "against": against.to_string_lossy(),
            "error": err,
        })
        .to_string(),
        OutputFormat::Text => err.to_string(),
    };
    (ExitCode::from(2), out)
}

/// Applies the rule files of the mod `mod_id` in `mod_dir` to `book`, in
/// name order. Returns the files' names and how many rules they set.
pub(crate) fn validate_mod_rules(
    mod_dir: &Path,
    mod_id: &str,
    book: &mut RuleBook,
) -> Result<(Vec<String>, usize), String> {
    let rules_dir = mod_dir.join("rules");
    if !rules_dir.is_dir() {
        return Ok((Vec::new(), 0));
    }
    let entries = fs::read_dir(&rules_dir)
        .map_err(|err| format!("reading directory {}: {err}", rules_dir.display()))?;
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries {
        let entry =
            entry.map_err(|err| format!("reading entry in {}: {err}", rules_dir.display()))?;
        let path = entry.path();
        if path.is_file()
            && path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
        {
            let name = entry.file_name().to_string_lossy().into_owned();
            files.push((name, path));
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut names = Vec::with_capacity(files.len());
    let mut changed = 0usize;
    for (rel, full) in files {
        let text = fs::read_to_string(&full)
            .map_err(|err| format!("reading rule file {}: {err}", full.display()))?;
        let n = book
            .apply_mod_toml(&text, mod_id)
            .map_err(|err| format!("{}: {err}", full.display()))?;
        names.push(rel);
        changed += n;
    }
    Ok((names, changed))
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

fn toml_escape_basic(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\x7f' => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{:04X}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

fn sanitize_mod_id(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        let low = ch.to_ascii_lowercase();
        if low.is_ascii_lowercase() || low.is_ascii_digit() || matches!(low, '.' | '_' | '-') {
            out.push(low);
        } else {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches(|c| c == '.' || c == '-').to_string();
    if trimmed.is_empty() {
        "kjk_mod".to_string()
    } else {
        trimmed
    }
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

    let bench_err = |msg: &str| {
        let out = match format {
            OutputFormat::Json => json!({
                "schema_version": 1,
                "status": "error",
                "error": msg,
            })
            .to_string(),
            OutputFormat::Text => msg.to_string(),
        };
        (ExitCode::from(2), out)
    };

    let mut mod_id: Option<String> = None;
    let mut mod_hooks: Option<session::mod_hooks::ProfileMods> = None;
    let mut view_stats: Option<session::mod_hooks::ViewBenchStats> = None;
    let mut rules = RuleBook::default();

    if let Some(raw_path) = path {
        let (mod_dir, manifest_path) = if raw_path.is_dir() {
            (raw_path.to_path_buf(), raw_path.join("mod.toml"))
        } else {
            let dir = raw_path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from("."));
            (dir, raw_path.to_path_buf())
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
        if let Err(err) = validate_mod_rules(&mod_dir, &manifest.id, &mut rules) {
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

    let (level, start) = sim::timing::crowd(actors, false, 0);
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
    let scene = sim::timing::Scene {
        level: &level,
        start: &start,
        world: &make_world,
        rate: sim::TickRate::default(),
        input: sim::timing::Input::ByTick(&no_input),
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
    let mut cases = vec![sim::timing::Case {
        name: "baseline",
        hooks: &baseline_hooks,
    }];
    let mod_case_label = mod_id.clone().unwrap_or_else(|| "mod".to_string());
    if mod_hooks.is_some() {
        cases.push(sim::timing::Case {
            name: &mod_case_label,
            hooks: &modded_hooks,
        });
    }
    let timed = sim::timing::time(&scene, &cases, runs);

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
        OutputFormat::Json => json!({
            "schema_version": 1,
            "status": "ok",
            "mod_id": mod_id,
            "sections": sections,
        })
        .to_string(),
        OutputFormat::Text => {
            let mut text = String::new();
            text.push_str(&sim::timing::header(rewind));
            text.push_str(&sim::timing::rows(actors as usize, &timed));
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

/// Fallback when built without the `probes` feature (`sim::timing` is absent).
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
    let out = match format {
        OutputFormat::Json => json!({
            "schema_version": 1,
            "status": "error",
            "error": msg,
        })
        .to_string(),
        OutputFormat::Text => msg.to_string(),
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
