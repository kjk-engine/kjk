//! `kjk profile`: validate profiles (`check`) and
//! check/capture read-only install purity manifests (`purity`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use kjk_game::profile::{LoadedProfile, manager_paths, named_file};
use serde_json::json;
use vfs::Game;
use vfs::profile::{CleanManifest, InstallPurity, check_install_purity};

use crate::cli_mod::OutputFormat;

#[derive(clap::Subcommand)]
pub(crate) enum ProfileCommand {
    /// Validate a profile TOML file, its layer entries, and any rule overlays.
    Check {
        /// Path to the profile TOML file (`profiles/<name>.toml`).
        path: PathBuf,
        /// Print validation summary as one JSON object.
        #[arg(long)]
        json: bool,
    },
    /// Inspect an install folder against a clean-install BLAKE3 manifest,
    /// or capture a manifest file outside the install directory.
    Purity {
        /// `k1`, `tsl`, or `ja`.
        game: String,
        /// Optional path to an expected `CleanManifest` TOML file.
        #[arg(long)]
        manifest: Option<PathBuf>,
        /// Write a newly captured `CleanManifest` TOML to this path (never inside the install).
        #[arg(long)]
        capture: Option<PathBuf>,
        /// Print result as one JSON object.
        #[arg(long)]
        json: bool,
    },
    #[command(flatten)]
    Manage(crate::cli_manager::ProfileManage),
}

/// Shared loader for `--profile` flags of the commands that only read the
/// profile, such as `sim replay` and `sim view`.
pub(crate) fn load_flag(path: Option<&Path>) -> Result<Option<Arc<LoadedProfile>>, ExitCode> {
    Ok(load_flag_with_file(path)?.map(|(_, loaded)| loaded))
}

/// Like [`load_flag`], with the profile's file, for the commands that start
/// the game (`play`, `host`, `join` and the start without a command). The
/// run plays the profile (`installs::play_profiles`). The other game's
/// active profile decides which of its mods count when the profile's game
/// borrows from it (`installs::keep_beside`).
pub(crate) fn load_flag_with_file(
    path: Option<&Path>,
) -> Result<Option<(PathBuf, Arc<LoadedProfile>)>, ExitCode> {
    load_file(path).map_err(|error| {
        eprintln!("{error}");
        ExitCode::from(2)
    })
}

/// Like [`load_flag_with_file`], with the reason when kjk cannot load the
/// profile.
pub(crate) fn load_file(
    path: Option<&Path>,
) -> Result<Option<(PathBuf, Arc<LoadedProfile>)>, String> {
    let Some(path) = path else {
        return Ok(None);
    };
    let here = kjk_game::jedi_academy_here(&kjk_game::discover());
    match LoadedProfile::from_flag(path, manager_paths().as_ref(), here) {
        Ok((file, loaded)) => {
            loaded.say_paused(&file.display());
            kjk_game::installs::play_profiles(vec![Arc::clone(&loaded)]);
            let beside = kjk_game::profile::active_beside(loaded.profile.game);
            kjk_game::installs::keep_beside(beside);
            Ok(Some((file, loaded)))
        }
        Err(error) => Err(format!("--profile: {error}")),
    }
}

/// Runs a `kjk profile` command. `profile` is the global `--profile` flag.
pub(crate) fn run(cmd: ProfileCommand, profile: Option<&Path>) -> ExitCode {
    match cmd {
        ProfileCommand::Manage(cmd) => crate::cli_manager::run_profile(cmd, profile),
        ProfileCommand::Check { path, json } => {
            run_check(&named_file(&path, manager_paths().as_ref()), json)
        }
        ProfileCommand::Purity {
            game,
            manifest,
            capture,
            json,
        } => run_purity(&game, manifest.as_deref(), capture.as_deref(), json),
    }
}

fn hex32(bytes: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn run_check(path: &Path, as_json: bool) -> ExitCode {
    let format = match as_json {
        true => OutputFormat::Json,
        false => OutputFormat::Text,
    };
    let said = |text: &str| {
        crate::cli_manager::report(None, (text, format), &["name", "applied_rule_files"])
    };
    let loaded = match LoadedProfile::from_file(path) {
        Ok(loaded) => loaded,
        Err(error) => {
            if as_json {
                let report = json!({ "status": "error", "path": path, "error": error });
                outln!("{}", said(&report.to_string()));
            } else {
                eprintln!("{}", said(&error));
            }
            return ExitCode::from(2);
        }
    };

    let digest = hex32(&loaded.profile.digest());
    let edition = format!("{:016x}", loaded.rules.edition());
    let handshake_edition = format!("{:016x}", loaded.rules.handshake_edition());
    let applied_files: Vec<String> = loaded
        .applied_rule_files
        .iter()
        .map(|p| p.display().to_string())
        .collect();

    let text = if as_json {
        json!({
            "status": "ok",
            "name": loaded.profile.name,
            "game": loaded.profile.game.key(),
            "schema_version": loaded.profile.schema_version,
            "layers": loaded.profile.layers.len(),
            "applied_rule_files": applied_files,
            "applied_rule_count": loaded.applied_rule_count,
            "edition": edition,
            "handshake_edition": handshake_edition,
            "digest": digest,
        })
        .to_string()
    } else {
        format!(
            "profile {} ({}, schema v{}): {} layer(s), {} rule override(s) from {} file(s), edition {}, handshake {}",
            loaded.profile.name,
            loaded.profile.game.key(),
            loaded.profile.schema_version,
            loaded.profile.layers.len(),
            loaded.applied_rule_count,
            applied_files.len(),
            edition,
            handshake_edition,
        )
    };
    outln!("{}", said(&text));
    ExitCode::SUCCESS
}

fn run_purity(
    game_raw: &str,
    manifest_path: Option<&Path>,
    capture_path: Option<&Path>,
    as_json: bool,
) -> ExitCode {
    let Some(game) = Game::from_key(game_raw) else {
        eprintln!("{game_raw}: expected k1, tsl, or ja");
        return ExitCode::from(2);
    };
    let discovery = kjk_game::discover();
    let Some(install) = discovery.get(game) else {
        eprintln!("{}: install not found", game.key());
        return ExitCode::from(2);
    };

    if let Some(out_path) = capture_path {
        let extra_prefixes = match game {
            Game::Kotor1 | Game::Kotor2 => vec!["override/".into()],
            Game::JediAcademy => vec![],
        };
        let manifest = match CleanManifest::from_dir(game, &install.data_root, extra_prefixes) {
            Ok(manifest) => manifest,
            Err(error) => {
                eprintln!("capturing manifest: {error}");
                return ExitCode::FAILURE;
            }
        };
        if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty())
            && let Err(error) = fs::create_dir_all(parent)
        {
            eprintln!("creating {}: {error}", parent.display());
            return ExitCode::FAILURE;
        }
        if let Err(error) = fs::write(out_path, manifest.to_toml()) {
            eprintln!("writing {}: {error}", out_path.display());
            return ExitCode::FAILURE;
        }
        if as_json {
            outln!(
                "{}",
                json!({
                    "game": game.key(),
                    "action": "captured",
                    "files": manifest.files.len(),
                    "manifest": out_path,
                })
            );
        } else {
            outln!(
                "captured {} clean manifest ({} files) to {}",
                game.key(),
                manifest.files.len(),
                out_path.display()
            );
        }
        return ExitCode::SUCCESS;
    }

    let manifest = match manifest_path {
        Some(path) => {
            let text = match fs::read_to_string(path) {
                Ok(text) => text,
                Err(error) => {
                    eprintln!("reading manifest {}: {error}", path.display());
                    return ExitCode::from(2);
                }
            };
            match CleanManifest::from_toml(&text) {
                Ok(parsed) => Some(parsed),
                Err(error) => {
                    eprintln!("invalid manifest {}: {error}", path.display());
                    return ExitCode::from(2);
                }
            }
        }
        None => None,
    };

    let purity = match check_install_purity(&install.data_root, manifest.as_ref()) {
        Ok(purity) => purity,
        Err(error) => {
            eprintln!("checking purity: {error}");
            return ExitCode::FAILURE;
        }
    };

    if as_json {
        let value = match &purity {
            InstallPurity::Unknown => json!({"game": game.key(), "purity": "unknown"}),
            InstallPurity::Clean => json!({"game": game.key(), "purity": "clean"}),
            InstallPurity::Dirty { modified, extra } => json!({
                "game": game.key(),
                "purity": "dirty",
                "modified": modified,
                "extra": extra,
            }),
        };
        outln!("{value}");
    } else {
        match &purity {
            InstallPurity::Unknown => {
                outln!("{}: unknown purity (no manifest supplied)", game.key());
            }
            InstallPurity::Clean => outln!("{}: clean", game.key()),
            InstallPurity::Dirty { modified, extra } => outln!(
                "{}: dirty ({} modified, {} extra)",
                game.key(),
                modified.len(),
                extra.len()
            ),
        }
    }
    ExitCode::SUCCESS
}
